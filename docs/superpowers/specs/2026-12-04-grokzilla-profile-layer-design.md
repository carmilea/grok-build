# Grokzilla profile layer

Umbrella design for turning this fork into Grokzilla (`gz`): one typed configuration layer that decides how the agent behaves per provider, per purpose, per run and per mode, plus the features that sit on it (compaction strategies, swarm, SQLite run state, agent modes, outside voice).

Status: approved by the owner on 2026-12-04, including the author's calls in section 9. Sibling cache sharing decided yes.

Companion documents:

- `docs/superpowers/specs/2026-12-04-provider-performance-design.md` — in-flight Kimi/Neon work. It is a **prerequisite**; this design generalizes what it introduces.
- `reports/Coding agent reasoning loop styles.md` and `research_notes/Coding agent reasoning loop styles/` — the research this design draws on. Read the report's "Verification notes" before citing any figure from it.

## 1. Intent

Grokzilla should run each model the way that model works best, and let the owner choose, by name, how the agent behaves: which model does which job, how context is compacted, how multi-agent runs are shaped, and what a session is allowed to do.

The reasons, in the owner's words and from the research:

- Better context management, a bit more structure in context and memory, and full use of the most capable models go a long way.
- When a vendor needs a feature or capability (Anthropic, OpenAI, Kimi, Gemini, H2O), it gets implemented behind a named behavior, and the same rule holds for every other mode.
- A model performs best in the harness conventions it was trained on. The owner's observation is that OpenAI showed better benchmark results under Codex than under a vanilla harness; the research agrees that harness choice moves results for a fixed model, and that more harness is not automatically better.

Today these decisions are scattered: about ten purpose-specific model pins with separate resolvers, 60-plus `ApiBackend` match sites, provider policy by host and model-name detection, one compaction implementation, no swarm, and no cross-session run state.

## 2. Goals

1. One resolver and five typed tables in `config.toml`: provider behaviors, model roles, compaction strategy, execution profiles, agent modes. Tables support inheritance; flags and environment override per run.
2. Every existing configuration key keeps working, as an alias into the new tables.
3. Provider behavior is declared as capability data. Code is written only where a capability needs logic.
4. Purpose-based model assignment is visible and editable in the settings screen, listing only models able to do that job, with "inherit primary" always available.
5. Compaction is selected from a strategy registry. Every strategy keeps provider reasoning and tool-call pairing intact.
6. `/workflow`, `/swarm` and `/goal` share one execution-profile type.
7. A new `/swarm`: coordinator, workers, verifier, shared board.
8. SQLite holds durable operational state. TOML stays the human-edited configuration. JSONL transcripts stay the canonical history.
9. Named agent modes bundle tools, permissions, reasoning effort, model route and limits, including a ticket-queue mode and a typed-flow mode.
10. Outside voice: an independent second-opinion model with an off / on / auto toggle.
11. A measurement harness so a behavior profile or compaction strategy becomes a default on evidence.
12. The useful parts of pi's design, each switchable in settings, per behavior and per model: a lean harness weight, a session tree, loop hooks, and separate steering and follow-up input.
13. pi's first-start behavior: no wizard, a start header that shows everything loaded, and a way to supply a model API key.

## 3. Non-goals

- No dedicated native client per vendor (rejected approach C).
- No native Gemini Interactions transport and no Antigravity `agy acp` bridge. Those stay deferred as in the provider-performance spec.
- No Codex CLI subprocess bridge. Outside voice calls a model through Grokzilla's own transports.
- No dependency on H2O's hosted Flow product; its API is not publicly documented. The flow mode is native.
- No storage move away from `~/.grok` and no destructive migration.
- No live prompts or streaming events in SQLite.
- No rename of internal crates or protocol identifiers.

## 4. Anti-goals

These would make the work a failure even if it functions:

- An existing user configuration that behaves differently after upgrade without the user changing anything.
- A compaction strategy or model switch that produces a provider 400 from broken reasoning replay or an unpaired tool call.
- A multi-agent run (workflow, swarm, goal) that starts without an explicit ask or an enabling setting, or runs without a budget.
- Code or prompts sent to a second provider without the user having enabled it and seen which provider.
- A second settings surface that drifts from the first.
- A profile shipped as default with no measurement behind it.

## 5. Constraints

- **Authorship:** commits list only the owner's identity, no co-author trailers (`CLAUDE.md`, enforced in CI).
- **Graph analysis:** run GitNexus impact before editing any function, class or method, and change analysis before committing (`CLAUDE.md`).
- **Prerequisite:** the provider-performance work is uncommitted on `grokzilla-performance` and another session is editing it. This design starts after that lands. It introduces `provider_policy.rs`, `PromptCachePolicy`, provider-level `prompt_cache_key` / `prompt_cache_ttl` / `reasoning_effort`, and rejected-attempt usage accounting, all of which this design absorbs.
- **Compatibility:** `~/.grok` configuration, credentials, sessions and workspace data stay readable. Config layering order (`xai-grok-config/src/config_layers.rs`) is unchanged.
- **Settings registry is metadata only** (`xai-grok-pager/src/settings/registry.rs`): writes go through typed actions and `set_*` functions in `shell/util/config/settings_writes.rs`. New settings follow that pattern.
- **SQLite:** `rusqlite` 0.37 bundled, as already used in seven crates; journal mode chosen through `xai-sqlite-journal` so network filesystems are handled.
- **Implementation route:** the owner intends to implement this with a rebuilt Grokzilla using its goal mode. Each stage below therefore has checks a machine can run.

## 6. Approaches

**A. One profile layer — chosen by the owner.** Five typed tables, one resolver, aliases for existing keys, capability data for providers. Costs a staged resolver rewrite across the config, sampler and session crates. Every later feature becomes a table entry.

**B. Add keys where missing.** Keep today's structure; add swarm, compaction-strategy and outside-voice keys. Fast and low risk, but each addition brings another resolver and fallback rule and deepens the existing scatter. Rejected, though its backward compatibility is kept as A's alias layer.

**C. Dedicated adapter per vendor.** Highest fidelity per vendor, but duplicates streaming, retry and usage code. Already rejected in the provider-performance spec for that reason.

## 7. Design

### 7.1 The profile layer

Five tables. Names are the builder's to adjust if they collide; the shapes are the design.

```toml
[behaviors.<id>]      # how to talk to a model family
[roles]               # which model does which job
[compaction]          # existing section, gains `strategy` and strategy options
[profiles.<name>]     # execution profile for workflow / swarm / goal
[modes.<name>]        # named agent mode
```

Resolution precedence, highest first: CLI flag, environment variable, active mode, project `.grok/config.toml`, user `config.toml`, managed layers as today, built-in defaults. A table entry may name `inherits = "<other>"`; inheritance is single-parent and cycles are a load error.

One resolver produces a `ResolvedProfile` for a session and for each child agent. Everything that samples a model (main turn, side call, compaction, subagent, workflow agent, goal role, outside voice) asks the resolver and nothing else. The existing per-purpose resolvers (`resolve_aux_model_sampling_config`, `compaction_sampling_config_for`, `resolve/turn_summary.rs`, `resolve/session_recap.rs`, `resolve/auto_mode.rs`, goal role models, `[subagents.models]`) become thin callers of it.

**Aliases.** Every current key maps to a new location and keeps its current precedence relative to other current keys. A new key wins over its alias when both are set, and the load reports the conflict once. Aliases are removed in stage 7.

**Settings surface.** `/options` is added as an alias of `/settings`. In stage 1 the existing modal gains the roles and the other new entries (compaction strategy, default execution profile, default mode, orchestration opt-in, outside voice). In stage 3b the modal is replaced by the options panel in 7.10. There is one surface at every stage.

### 7.2 Provider behaviors

A behavior describes a model family's conventions in four groups.

| Group | Fields (capability data) |
|---|---|
| Wire | transport (`responses`, `messages`, `chat_completions`); reasoning replay class; cache mechanism; tool-call pairing rules; server-side compaction support; sampling parameters to omit; request size limit |
| Tool dialect | edit format (`apply_patch`, string-replace editor, whole-file); shell tool shape; parallel tool calls allowed; plan/todo tool exposed |
| Prompt | system prompt template; verbosity; whether planning instructions are included |
| Loop | nudge policy (todo gate, repeated-action detector, long-reasoning reminder); empty-response retry bound; effort levels and default |

Reasoning replay classes, taken from the research and the owner's saved taxonomy:

- `signed` — Anthropic thinking with signature; replay verbatim; drop anything without this provider's signature (today's Patch 3 guard at `conversation/messages.rs:260-283`).
- `encrypted` — Responses `encrypted_content`; replay verbatim, item ids preserved.
- `visible_required` — visible `reasoning_content` that must be sent back (Kimi K3 per the provider-performance spec).
- `visible_ignored` — harmless to resend; may be dropped to save tokens.
- `visible_forbidden` — must not be resent (DeepSeek reasoner).
- `none`.

The class is data per behavior, and may be overridden per model. Where sources disagree (the research report and the saved taxonomy differ on Kimi), the built-in value follows the provider-performance spec and a wire test pins it.

**Where code is needed.** A small trait with default implementations covers the capabilities that are logic rather than data: reasoning filtering on replay and on model switch, cache marking (breakpoints versus key versus implicit), and provider-native compaction. `ApiBackend` match sites migrate to the behavior over time; the three transports and stream parsers stay as they are.

**Built-in behaviors** (the builder may split or merge): xAI Responses; Anthropic Messages; OpenAI Responses (Codex conventions: `apply_patch`, terse prompt, plan tool, no reasoning instructions); generic OpenAI-compatible chat; Kimi direct; Gemini OpenAI-compatible; DeepSeek; h2oGPTe (OpenAI-compatible at `/openai_api/v1`, tool calling on, reasoning parameters off unless configured, since H2O does not document them).

The host and slug detectors from the provider-performance work (`direct_kimi_policy`, `is_neon_openai`, `apply_direct_provider_defaults`) become the rule that picks a default behavior for an unconfigured model. They never override an explicit `behavior = "<id>"` on a provider or model.

**Switching models mid-session** runs the outgoing history through the incoming behavior's replay filter. Within a family, native reasoning is replayed unchanged. Across families, native reasoning blocks can never be replayed, and what happens instead is configurable. Decided by the owner on 2026-12-04: the default is a handoff note with a configurable size.

```toml
[behaviors.<id>.model_switch]
reasoning       = "note"   # drop | note | text
note_max_tokens = 400
```

- The incoming model's behavior governs, since it is the one receiving the history. Like every behavior field, it can be overridden per model and per mode.
- `drop` removes the previous family's reasoning and adds nothing. This was the rule before this design.
- `note` removes it and inserts one plain-context handoff note: what was decided, why, and what was ruled out. The note is labeled as notes from the previous model and is never presented as the incoming model's own thinking or as a reasoning block. It is built from the session ledger plus any readable reasoning or provider summaries from recent turns, and is capped at `note_max_tokens`. When stage 4's ledger is not yet available, it is built from readable reasoning and summaries alone.
- `text` inserts the previous family's readable reasoning as tagged plain text, pi-style, also capped at `note_max_tokens` per turn carried over. Sealed reasoning has no readable form, so only its provider summary, if any, is carried.
- The note is written once at the switch and stored in history, so it is not regenerated each turn and does not disturb the prompt cache afterwards.
- A switch back to the original family within the same session resumes replaying that family's own stored native reasoning, which is never deleted from the transcript.

**Settings naming.** Every option in the settings screen sits in a group named for the configuration table it writes, so the screen and `config.toml` read the same way: Behaviors, Model roles, Compaction, Execution profiles, Modes. An option's label follows its key path; this one appears under Behaviors as "Model switch: reasoning" and "Model switch: note size". The existing `SettingCategory` values gain these groups; existing options move only where they belong to one of the five tables.

### 7.3 Model roles

```toml
[roles]
primary        = "grok-4.6"
compaction     = "claude-sonnet-5-5"
summaries      = "inherit"      # turn summary, session recap, titles
subagent       = "inherit"
planner        = "inherit"
executor       = "inherit"
verifier       = "inherit"
outside_voice  = "gpt-5.2-codex"
web_search     = "inherit"
image          = "inherit"
classifier     = "inherit"      # auto-mode
memory         = "inherit"      # flush / consolidation
```

- A role value is a model id, optionally with an effort (`{ model = "...", effort = "low" }`), or `"inherit"` meaning primary.
- Each role declares the capabilities it needs (for example `image` needs vision; `compaction` needs a context window at least as large as the conversation being compacted, or a strategy that chunks). The settings selector lists only configured models that meet them.
- `compaction` applies to manual and automatic compaction alike. They already share `run_compact_inner`; this makes the single choice explicit. The dead `CompactionPolicy.compact_model` stub is removed or wired, not left.
- Goal roles (`planner_model`, `strategist_model`, `skeptic_models`), `[subagents.models]`, `[compaction] model`, `[models]` aux keys and `fork_secondary_model` alias into this table. Per-agent-definition `model` still wins for that agent.
- Today's fallback rule for compaction (one retry on the session model) is kept and generalized: a role whose model fails falls back to primary once, visibly.

### 7.4 Compaction strategies and context

A strategy takes the conversation and a target size and returns a replacement history plus a record of what it removed. The registry is a closed set compiled into the binary, selected by name.

| Strategy | What it does | Source |
|---|---|---|
| `summary` | Today's default; short or 9-section prompt | existing |
| `transcript`, `segments` | Today's other `CompactionMode` values | existing |
| `handoff` | Writes a handoff brief (goal, state, decisions, next steps) and starts the next window from it | Codex-inspired |
| `native` | Uses the provider's own compaction when the behavior supports it | Codex `/responses/compact`; xAI `compactions_remaining` |
| `evict` | Removes old tool call/result pairs and keeps prose and code verbatim; no model call | research (structured eviction) |
| `hierarchical` | Summaries of summaries with an index, for very long sessions | extends `segments` |

Invariants every strategy must pass, as shared tests:

1. No tool result without its call and no call without its result in the output.
2. The output replays cleanly under the active behavior's reasoning class.
3. The latest unanswered tool round is untouched.
4. Summary entries that a strategy generates are checked against the source; entries with no supporting source text are dropped. This is my call, based on a 2026 preprint attributing most compaction failures to unsupported summary entries.

`[compaction] strategy` sets the default; a mode or execution profile may override it. Existing tool-result pruning (`PruningConfig`) stays as a separate, earlier tier and is not a strategy.

**Structured context and memory.** Two additions, both my proposals:

- **Session ledger.** A small structured record per session (objective, decisions, files touched, open tasks, verified facts), updated mechanically from tool activity and todo changes rather than by a model. Every strategy carries it across compaction verbatim. It lives in SQLite with a JSON export beside the transcript.
- **Memory on by mode.** Memory v2 stays off by default globally; a mode can turn it on. No change to the memory engine itself.

### 7.5 Execution profiles, workflow and swarm

```toml
[profiles.default]
roles          = { planner = "inherit", executor = "inherit", verifier = "inherit" }
concurrency    = 8
context        = "fresh"        # fresh | fork
worktree       = "isolated"     # isolated | shared | none
max_turns      = 0              # 0 = unlimited per agent
agent_budget   = 128
token_budget   = 0
verification   = "verifier"     # none | verifier | outside_voice | both
retry_limit    = 1
cache_scope    = "shared_siblings"  # per_agent | shared_siblings
compaction     = "inherit"
```

- One type serves `/workflow`, `/swarm` and `/goal`. Flags override per run (`--profile`, `--concurrency`, `--agent-budget`, `--effort` as today); settings choose the default; named profiles make runs repeatable.
- Existing limits remain hard ceilings: `MAX_AGENT_BUDGET`, `MAX_PARALLEL`, `[subagents] max_concurrent`, `MAX_SUBAGENT_DEPTH = 1`.
- **Opt-in.** `orchestration = "explicit" | "ask" | "auto"`, default `explicit`: a run starts only from the slash command or an explicit request. `ask` lets the model propose a run with its budget shown first. `auto` is for unattended use.

**Workflow** keeps the Rhai engine (`xai-workflow`). `AgentOpts` fields that overlap a profile take their defaults from it.

**Swarm** is new, built on the existing `task` subagents, CoW worktrees and `send_subagent_message`:

- The current session is the coordinator. It decomposes the task, creates board tasks with dependencies, and spawns named workers and at least one verifier.
- Workers get board tools: read new posts, post, claim a task, mark done. Verifiers read diffs and run checks, and post problems addressed to the worker responsible.
- The board, tasks, claims and checkpoints live in SQLite (7.6). Delivery to in-process agents is by channel after commit.
- Idle workers sleep and wake on an addressed post or an unblocked task.
- The run ends when all tasks are done and verified, the budget is exhausted, or the user stops it. Each worker's usage is recorded separately and folded into the parent report.
- Commands mirror workflow: `/swarm <task>`, `/swarm runs | pause | resume | stop`.

Default verifier ratio is one per four workers; my call, from Antigravity's documented pattern.

### 7.6 SQLite state

One database, `~/.grok/state/grokzilla.sqlite`, plus the existing separate databases, which are not merged in this work.

| Table group | Holds |
|---|---|
| Runs | workflow, swarm and goal runs; profile snapshot; status; budgets spent |
| Agents | per-run agents, role, model, worktree, checkpoint pointer |
| Tasks | board tasks, dependencies, claims |
| Board | messages with author, addressee, sequence number |
| Usage | per-attempt usage and cache statistics across sessions, accepted and rejected |
| Catalog | cached model catalogs per provider with fetch time |
| Sessions | searchable session metadata and the session ledger |

Rules:

- A single writer task owns all writes. Readers use their own connections.
- Post is write, commit, then notify. On restart each agent re-reads from its last-seen sequence number.
- Claims are a transaction, so one task has one owner.
- Schema versioning through `user_version` with forward-only migrations.
- JSONL remains canonical for history. If the database is missing or corrupt it is rebuilt from transcripts and run directories where possible; live board state for an interrupted swarm is the one thing that cannot be rebuilt, and that run is marked failed.
- Existing per-session `usage.json` keeps being written.

### 7.7 Agent modes

```toml
[modes.<name>]
inherits        = "default"
roles           = { primary = "...", ... }   # partial override of [roles]
effort          = "high"
tools           = { allow = [...], deny = [...] }
permission_mode = "default"
profile         = "default"                  # execution profile
compaction      = "inherit"
memory          = false
outside_voice   = "inherit"
limits          = { max_turns = 0, token_budget = 0 }
```

A mode is the main-session counterpart of an agent definition and reuses `AgentDefinition` fields where they overlap. `/mode <name>` switches; `--mode` selects at start; the default is a setting. Plan mode and permission modes keep working and are expressible as modes.

Built-in modes beyond `default`:

- **`tickets`** — ticket-queue mode in the style of `h2oai/tk`. Work is an ordered tree of tickets; the agent asks for the next unfinished leaf, completes it (using subagents for children of an epic), closes it and repeats. When the `tk` binary is on `PATH` and the workspace has `.tickets/`, the mode drives `tk` so the owner can watch with `tk tui`; otherwise the same queue is kept in the SQLite task tables. My call on the fallback.
- **`flow`** — typed-flow mode in the style of H2O Flow. The user describes a process; the agent drafts a fixed sequence of steps with typed inputs and outputs; the user approves; it is compiled to a workflow script using the existing `output_schema` support and run. Control flow is fixed before execution; the model works only inside steps.
- **H2O models** need no mode: they are a provider entry using the h2oGPTe behavior.

### 7.8 Outside voice

An independent second opinion from a model in a different family.

- `roles.outside_voice` picks the model. The selector warns when it is in the same family as primary, since the value comes from independence.
- Setting `outside_voice = "off" | "on" | "auto"`, default `off`, also reachable as `/outside-voice off|on|auto`.
  - `on`: available on demand via `/outside-voice [question]`.
  - `auto`: also runs at two gates — before a plan is approved and before a commit.
- It runs as a read-only subagent with a curated brief: the artifact (plan, diff, or a stuck-loop summary) and the task statement. It is not given the main agent's conclusion.
- Output returns as a labeled second opinion with disagreements listed. Nothing is applied automatically.
- Enabling `on` or `auto` shows which provider will receive code. A project config cannot enable it for a user who has it off; my call, for data-egress safety.
- Goal skeptics and the swarm or workflow verifier may resolve to `outside_voice` through `verification = "outside_voice" | "both"`.

### 7.9 Components adopted from pi

Added at the owner's request on 2026-12-04. Each is configurable in settings, per behavior, and per model. To make that uniform, one rule applies to all behavior fields: **any behavior field may be overridden for a single model** under that model's own configuration, and a mode may override it again for a session. Precedence is mode, then model, then behavior.

**Harness weight.** A behavior field `harness = "lean" | "standard" | "full"`.

- `lean` follows pi: a short system prompt, the core tools only (read, write, edit, shell), no todo gate, no reminders, planning left to the model. Intended for frontier models; the research found stronger models did as well or better with a plain shell at lower cost.
- `standard` is today's Grok harness.
- `full` adds the structured extras (plan tool, todo gate, long-reasoning reminder, verification nudges) for models that benefit from scaffolding.
- Safety behavior is not part of harness weight: permission modes, approval gates and repeated-action hard stops apply at every weight.
- The default per built-in behavior is set from the stage 2 measurements, `standard` until then.

**Session tree.** Branch a session to work on a side task, then return to the branch point with only a summary of the branch, so the main context is not filled by the detour. No model call is needed to branch; the return summary uses the `summaries` role.

- Commands `/branch [label]`, `/rewind [point]`, `/tree`. The agent may also branch itself when a setting allows it: `session_tree = "off" | "manual" | "agent"`, default `manual`.
- Built on the existing fork support (`fork_context`, fork secondary model) rather than a new mechanism. The builder confirms how much of that can be reused.
- Each branch keeps its own JSONL transcript; the tree structure and branch summaries live in the SQLite session tables. The session ledger is shared across branches of one session.
- A rewind never rewrites a transcript; it starts a new branch from the chosen point.

**Loop hooks.** pi exposes loop events to extensions in place of built-in features. Grokzilla already has hooks and plugins, so this extends the existing hook events rather than adding a second system. New events: before a request is built (may transform the context sent, never the stored history), after a response is accepted, model or behavior change, before and after compaction, mode switch, branch and rewind, and swarm board post. A hook that fails or times out is skipped with a notice and never blocks the loop.

**Mid-turn input.** pi separates steering (delivered after the current tool calls, before the next model call) from follow-up (delivered only when the agent would otherwise stop). Setting `mid_turn_input = "steer" | "follow_up"`, with a key to send the other kind. The builder first checks what the current queueing does and keeps that as the default.

**Not adopted:** pi's absence of permission prompts by default. pi's conversion of another provider's thinking into tagged text is available as the `text` option of the model-switch setting (7.2) but is not the default.

### 7.10 Options panel

Requested by the owner on 2026-12-04: the options screen should work like Midnight Commander and look like btop. The layout below was shown to the owner and accepted; color is a stated priority.

```
 Left   File   Profile   View   Help                      mode: default
╭─¹tables──────────────────╮╭─²options: Behaviors › anthropic────────────╮
│ ▸ Behaviors              ││ transport        messages           default │
│   ▾ anthropic            ││ harness          standard ▾            user │
│     model_switch         ││ edit format      string-replace     default │
│   ▸ openai-responses     ││ ─ model_switch ──────────────────────────── │
│   ▸ kimi                 ││ reasoning        note ▾                user │
│ ▸ Model roles            ││ note size        400 tokens            user │
│ ▸ Compaction             ││                                             │
│ ▸ Execution profiles     ││ ╭─help─────────────────────────────────╮    │
│ ▸ Modes                  ││ │ What happens to another family's     │    │
│                          ││ │ reasoning when you switch models.    │    │
│                          ││ ╰──────────────────────────────────────╯    │
╰──────────────────────────╯╰─────────────────────────────────────────────╯
╭─³context────────╮╭─⁴cache──────────╮╭─⁵roles (tokens today)────────────╮
│ ████████░░ 78%  ││ hit ▁▃▅▇▇▆▇ 91% ││ primary ██████░  compaction █░░░  │
╰─────────────────╯╰─────────────────╯╰───────────────────────────────────╯
 1Help 2Save 3TOML 4Edit 5Copy 6Rename 7New 8Delete 9Menu 10Quit
```

**Structure, from Midnight Commander**

- Two panes; Tab switches. Left is the tree of the five configuration tables; right is the options for the selection, with inline help.
- Compare mode: either pane can show a second profile, mode or configuration layer. F5 copies the selected setting across.
- A function-key bar and a pull-down menu, so every action is discoverable.
- F3 shows the TOML the selection writes.
- Options that predate the five tables (appearance, mouse, editor, privacy and the rest) appear as further top-level entries in the tree, unchanged in meaning.

**Look, from btop**

- Rounded boxes with a title set into the border and a numbered hotkey to jump to each.
- A live strip: context fill, cache hit rate over recent requests, token spend per model role.
- A source tag on every option (default, user, project, mode).
- The active mode in the title bar, switchable from there.

**Color**

- Each panel has its own accent color for its border and title, as in btop, so panels are told apart at a glance.
- Meters use a gradient that shifts as they fill (for example green to amber to red for context), and sparklines use the panel accent.
- Source tags are color-coded consistently everywhere: one color each for default, user, project and mode.
- Changed-but-unsaved values are highlighted until saved.
- All colors come from the existing theme system, so every built-in theme defines the panel accents and a user theme can restyle them. Color is never the only signal: tags and meters also carry text, and the panel stays usable in a no-color terminal.

**Built on what the pager already has**

The owner pointed out on 2026-12-05 that the existing clickable menus (the goal status detail, the agent dashboard and others) already look good. The panel is an extension of that visual language, not a new one.

- Reuse the existing building blocks in `xai-grok-pager/src/views`: the modal window, list pane, modal and overlay lists, picker, the dashboard's header and action row, its peek panel, and the goal detail view. Rounded borders are already in use across these views.
- The dashboard's pattern of a header row, an action row with a keyboard cursor, a list, and a peek panel is the model for the panel's two panes and help box.
- Everything is clickable as well as keyboard-driven, matching the existing menus: tree entries, option rows, the key bar, the menu bar, and the live-strip panels.
- Status-line chips become entry points, the way the goal status and dashboard chips are today: clicking the model opens Model roles, the mode opens Modes, context fill opens Compaction.
- New visual pieces (per-panel accent colors, gradient meters, source tags, the subcell canvas from 7.14) are added as shared components so the existing menus can adopt them too, and the whole application keeps one look.

**Rules**

- `/options` and `/settings` open this panel. It replaces the current settings modal; there is one surface.
- The settings registry stays metadata-only and writes still go through typed actions.
- The panel degrades on narrow terminals: below a width the builder chooses, it shows one pane at a time and hides the live strip.
- The live strip reads from the state database (7.6) and from the running session. It never triggers model calls.
- The pager renders with ratatui on crossterm; rounded borders, braille art and per-glyph color blending are already used there. Denser block glyphs and per-terminal glyph selection are new and come from the subcell canvas (7.14), with plain box drawing as the fallback.

### 7.11 First start and session start

Decided by the owner on 2026-12-04: Grokzilla adopts pi's first-start behavior, and adds a way to supply a model API key.

**First start**

- No setup wizard. Grokzilla draws its header and is ready for input.
- If no model has usable credentials, it says so in one line and names the two ways forward: sign in, or supply an API key. In non-interactive mode it exits with an error and the same guidance.
- Files and the state database are created on demand; there is no init step.

**Supplying an API key**

- `/login` offers "Use an API key" beside the existing xAI sign-in. The user picks a provider, pastes the key into a masked field, and picks a default model from that provider.
- Providers offered: every built-in behavior's provider (xAI, Anthropic, OpenAI, Moonshot/Kimi, Gemini, DeepSeek, h2oGPTe) plus "Custom OpenAI-compatible", which also asks for a base URL and writes a `[model_providers.<id>]` entry.
- The same thing is scriptable: `gz login --provider <id> --api-key-stdin`, which reads the key from standard input so it never appears in shell history or process lists.
- The key is checked with a request that costs nothing where the provider has one (for example listing models). A failed check reports the provider's error and stores nothing. Where no free check exists, the key is stored unchecked and the user is told so.
- Keys are stored in Grokzilla's existing credential store with owner-only permissions. They are never written to `config.toml`, never logged, never included in transcripts, and never shown again in full; the panel shows the provider and the last four characters.
- Environment variables keep working and take precedence, as today (`env_key` per provider). A stored entry may instead name a command that prints the key, for use with a secrets manager.
- `/logout` and the options panel can remove a stored key.
- After the first key is stored, the chosen model becomes `roles.primary` if none was set.
- Sign-in with another vendor's consumer subscription (Claude, ChatGPT and similar) is not part of this design. Whether it is permitted is set by each vendor's terms; API keys are the supported path.

**Default model.** The existing order is kept (flag, environment, configured default, remote hint), and gains pi's last step: if the configured default has no credentials, use the first provider in a fixed priority list that does, and say which model was chosen and why.

**Session start header**

Shown at every session start unless `quiet_startup` is set; warnings show even when it is.

- Version, and changelog entries since the version last run.
- Active mode, the primary model with its behavior and harness weight, and any role assigned to a different model.
- Everything loaded into context: instruction files, rule directories, skills, agent definitions, hooks, plugins, MCP servers.
- Outside voice state when it is not `off`, naming the provider.
- A footer with folder, model, context fill and running cost.

**Trust.** The existing folder-trust gating stays. Its rule is stated the way pi states it: trust gates only what can run code or change settings (project configuration, hooks, plugins, MCP servers, agent definitions). Instruction files load as they do today. The builder confirms the current gating matches this and lists any difference for the owner rather than changing it silently.

**Network at start.** No new network calls are added. The existing update check stays under `auto_update`. A single offline switch (`--offline` and an environment variable) disables every start-up network call, including model-catalog refresh. No telemetry is added, and nothing is downloaded at start.

### 7.12 Measurement

A harness that runs a fixed task set under a named behavior, compaction strategy or profile and reports pass rate, tokens, cache reads and writes, and wall time.

- Behaviors: a coding task set per model family, comparing the family's built-in behavior against the generic one.
- Compaction: retrieval questions and task continuation after a forced compaction.
- No paid run happens without explicit authorization, as in the provider-performance spec. Offline fixtures cover wire correctness.

### 7.13 Repository, licensing and release

Direction set by the owner on 2026-12-04. The license text itself is on hold; nothing in this section is to be written into license files until the owner says so.

**Repository**

- Grokzilla moves to a new repository with its own build, test and release pipeline. This repository (`grok-build`) remains the fork it is today.
- The new repository starts from this tree at the point stage 0 lands, following the same orphan-history model described in `PATCH.MD`.
- Decided: the new repository lives under the owner's personal GitHub account for now. A later move to an organization account is expected and must not break the tap, the update check or release addresses; the builder keeps the owner and repository name in one place in the build and release configuration.
- Open, owner's decision: whether the new repository's source is public or private (see below), and the repository's name.

**Licensing**

- The owner's own work is to be released under an end-user license agreement (EULA) owned by Akolades Inc., chosen because the owner can change it for future releases at will. The intent stated so far is free use for non-commercial purposes, with commercial use by separate agreement.
- A license can be changed freely only while Akolades Inc. holds full rights in its own code. Decided by the owner: outside contributions require a signed contributor agreement. A draft is at `docs/legal/contributor-agreement-draft.md`; it is a license grant with the right to relicense under any terms, the contributor keeps ownership, and it needs legal review before use.
- Today the authorship check rejects any commit not by the owner, so no outside contribution can land. That check stays as it is. When the owner decides to open the project to contributions, the check is changed to require a recorded agreement for every non-owner author, and merges are blocked without one.
- A change applies to releases made after it. Copies already released keep the terms they shipped with.
- Upstream code stays under Apache 2.0 regardless. Every distribution, source or binary, includes the Apache 2.0 text, the upstream copyright line, a statement that files were modified, and the third-party notices (`THIRD-PARTY-NOTICES`, the tools crate's notice file, `third_party/NOTICE`). A `gz` command prints them.
- The EULA text is to be reviewed by a lawyer before the first public release, together with the product name, since "Grok" is another company's mark and Apache 2.0 grants no trademark rights.

**Release pipeline**

- Continuous integration in the new repository carries over the existing checks, including the authorship check, adjusted to the new repository's permitted identity.
- A release workflow builds signed binaries for the supported platforms, attaches checksums and the license and notice files, and publishes a release.
- A Homebrew release step updates the formula in the project's tap with the new version and checksum. The existing release workflow and installer in this repository are the starting point; the builder confirms what they do today before porting them.
- Homebrew needs a download address it can reach without credentials. If the source repository is private, binaries are published from a separate public releases location and the tap points there.
- `gz update` and the update check read the new repository's releases, as the existing patches already do for this fork.

### 7.14 Subcell rendering and start splash

Raised by the owner on 2026-12-04: the sharp look of libtcod's subpixel rendering, and a start splash with a kaiju animation. libtcod itself is not used, because it draws into its own window and Grokzilla must run inside the terminal, including over SSH and in tmux. Its technique is reproduced in the terminal.

**Subcell canvas**

- A drawing surface in the pager addressed in pixels rather than character cells. Each cell is split into a grid of subpixels and drawn with the block character whose pattern matches, using the cell's foreground and background colors.
- Glyph sets, best first: octants (2 by 4 per cell), sextants (2 by 3), quadrants (2 by 2, what libtcod's subcell blit uses), half blocks (1 by 2). Braille (2 by 4 dots) is available for thin single-color lines such as graphs.
- A cell can show only two colors, so each cell's subpixels are reduced to the best two. This is the same limit libtcod works within. Art drawn for the canvas keeps to two colors per cell where sharp edges matter.
- The glyph set is chosen from what the terminal is known to draw well, with a setting to force one. Many terminals draw block elements themselves, pixel-exact; others depend on the font, where sextants and octants may be missing. Unknown terminals get quadrants or half blocks, which are safe nearly everywhere.
- Needs 24-bit color for full effect; with fewer colors it falls back to the theme palette.
- The canvas is shared: the splash, the options panel's meters and graphs (7.10), and any later visual use it. It reads colors from the theme system.
- Optional later step, not in this design's stages: true images through terminal graphics protocols where supported, falling back to the canvas.

**Start splash**

- A short animation, about 1.2 seconds, drawn on the subcell canvas: a kaiju silhouette rises, its dorsal fins charge with a ripple of color, a beam sweeps across and burns in the wordmark, and the frame settles into the start header (7.11).
- Art is authored as layered full-color character art (REXPaint or similar), converted at build time and embedded as compact frames. Effects such as the glow and beam are procedural.
- It never delays work: it plays while the session loads, any key skips it, and anything typed during it is kept as input.
- Setting `splash = "always" | "per_version" | "never"`, default `per_version` (author's call). It is skipped automatically when output is not a terminal, in non-interactive runs, with `quiet_startup`, and with no-color or reduced-motion preferences. Terminals without 24-bit color get a static single-color logo.
- **The creature is an original design** (author's call). It must not depict or closely resemble Godzilla, which is another company's character and mark. The design and the product name go to legal review together before public release.

## 8. Stages

Order differs from the first sketch in one respect: SQLite moves ahead of swarm because the board depends on it.

| Stage | Delivers | Done when |
|---|---|---|
| 0 | Provider-performance work merged | its own verification list passes |
| 0b | New repository with its own CI, release workflow and Homebrew release step (7.13) | a tagged release produces binaries with license and notice files; `brew install` from the tap installs that release; `gz update --check` sees it |
| 1 | Resolver, `[roles]`, aliases, `/options`, roles in settings | every existing config fixture resolves to the same models and efforts as before; role selectors filter by capability |
| 1b | First start and session start (7.11): no-model guidance, API-key entry and storage, default-model fallback, start header, offline switch | key never appears in config, logs or transcripts (tested); failed key check stores nothing; start with no credentials reaches a working model through `/login` alone; header lists every loaded resource |
| 2 | `[behaviors]`, replay classes, tool dialect and prompt selection, harness weight, per-model behavior overrides, detectors as defaults; measurement harness skeleton | wire tests per behavior; model-switch tests across every class pair; no behavior change for existing xAI and Anthropic fixtures |
| 3 | SQLite state database, writer task, migrations, cross-session usage | crash-and-reopen tests; rebuild-from-transcripts test |
| 3a | Subcell canvas and start splash (7.14) | canvas snapshot tests per glyph set and color depth; splash skipped in every listed condition; keys typed during the splash reach the prompt |
| 3b | Options panel (7.10): two panes, compare, key bar, color, live strip | every existing setting reachable and writable from the panel; snapshot tests per theme and in no-color; narrow-terminal fallback test |
| 4 | Compaction registry, `handoff`, `evict`, `native`, `hierarchical`; session ledger; session tree | all strategies pass the four invariants under every behavior; branch and rewind tests, including transcripts never rewritten |
| 5 | Execution profiles for workflow and goal; `/swarm` | existing workflow and goal tests unchanged under the default profile; swarm claim, resume and budget tests |
| 6 | `[modes]`, `tickets`, `flow`, outside voice; loop hooks; mid-turn input setting | mode switch tests; outside voice never runs when `off`; gate tests for `auto`; a failing hook never blocks the loop |

| 7 | Configuration migration and alias removal (see below) | a migrated config resolves identically to the original; no alias remains in the resolver |

Each stage is shippable alone and gets its own implementation plan.

**Stage 7, decided by the owner on 2026-12-04:** the work is not finished until configuration is fully migrated to the new tables. Aliases are a bridge, not a permanent feature.

- Stages 1 to 6 keep every old key working, so no upgrade changes behavior.
- The first Grokzilla release that contains all six stages ships a migration command that rewrites user and project `config.toml` files from old keys to the new tables, behavior-preserving, with a backup and a dry-run mode.
- That release warns at load for each old key still present, naming the replacement.
- The following release removes the aliases. An old key is then a load error that points at the migration command.
- Every alias added in stages 1 to 6 is listed in one table in the code, so removal is a single tracked change and none is forgotten.

Scope note: this covers configuration keys. Moving storage out of `~/.grok` remains a non-goal of this design.

## 9. Calls settled after builder review

A reviewer read this document as a builder would. None of its questions needed the owner; each is settled here as the author's call and can be overruled.

1. **Capability filtering before behaviors exist.** Stage 1 introduces a small model-capabilities value derived from fields the catalog already has (context window, reasoning-effort support, vision, backend search, tool streaming). Role selectors filter on it. Stage 2 extends the same value with behavior-derived capabilities; it does not replace it.
2. **Swarm coordinator.** The coordinator is the main session, and it does not block. Workers and verifiers run as background subagents; the coordinator's turn ends after it has set up the board and spawned them. An in-process swarm manager, modeled on the workflow manager, owns the run. The coordinator is woken by board events the way idle subagent completions wake it today, and the user can keep typing meanwhile. Pause, resume and stop act on the manager.
3. **Compaction model source.** `compaction_sampling_config()` calls the resolver for the `compaction` role. `CompactionPolicy.compact_model` is deleted. There is one source.
4. **Modes at runtime.** A mode is a resolver layer, applied live. `/mode` takes effect at the next turn boundary; no restart. A tool-set change alters the request prefix, so the first turn after a switch misses the prompt cache; the switch says so. Modes share field types with `AgentDefinition` but are not serialized into one.
5. **Ledger update point.** The session actor holds the ledger in memory and updates it in the same serialized path that records tool results and todo changes, so there is no race with compaction, which reads the in-memory copy. Persistence to SQLite is asynchronous through the writer task and adds no latency to tool calls.
6. **Tickets and swarm share the task tables.** Tasks carry parent, order, status, dependencies and an optional owner. The board is a separate table that `tickets` mode does not use. Stage 3 creates the task tables with both uses in mind.
7. **Outside-voice layer rule.** A one-off check: the `outside_voice` setting is read only from the user layer and the managed layers above it. The project layer's value is ignored with a one-time notice. No source tagging is added to the general merge.
8. **`cache_scope`.** Decided by the owner on 2026-12-04: sibling cache sharing is in. Stage 5 implements both `per_agent` and `shared_siblings`. Sharing applies only among siblings that resolve to the same model and behavior and start from the same prefix; any sibling that differs falls back to its own scope. `shared_siblings` is the default where the behavior's cache mechanism is key-based or breakpoint-based (author's call). Usage stays recorded per agent either way.

## 10. Left to the builder

- Exact Rust type and module names, and which crate hosts the resolver.
- The order in which `ApiBackend` match sites migrate to behaviors.
- Table and column definitions for the state database.
- Board tool names and message schema.
- Prompt text for `handoff`, the swarm coordinator, worker and verifier, and outside voice.
- Capability requirements per role beyond the examples given.
- The task sets for the measurement harness.

## 11. Open decisions for the owner

None outstanding. Decided on 2026-12-04:

- **Non-family default behavior:** a model defaults to its own family's behavior. Another behavior becomes the default for a model only if the stage 2 measurements show a clear, repeatable gap.
- **Aliases:** deprecated and removed; see stage 7.
- **Sibling cache sharing:** yes; see section 9, item 8.
