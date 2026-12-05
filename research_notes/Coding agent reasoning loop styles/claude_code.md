# Claude Code / Claude Agent SDK — Reasoning Loop Style

Sources accessed December 2026 from primary Anthropic documentation (code.claude.com, platform.claude.com, anthropic.com/engineering). All URLs verified during this research session. Where docs have been migrated (anthropic.com → claude.com, docs.anthropic.com → platform.claude.com / code.claude.com) the redirect chain is noted but the final live URL is cited.

---

## Shape of the loop

### Takeaway
Claude Code's agent loop is a three-phase cycle (gather context → take action → verify results → repeat) that ends only when Claude produces a response with no tool calls. The Agent SDK formalizes this as a "turn" abstraction with explicit termination conditions and an SDK-emitted `ResultMessage`.

### Cited Findings
- The loop is described by Anthropic as three phases that "blend together": **gather context**, **take action**, **verify results** — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- The formal loop in the Agent SDK runs: (1) receive prompt, (2) Claude evaluates and responds (may include text, tool calls, or both), (3) SDK executes requested tools, (4) results feed back into step 2, (5) repeat until Claude produces output with no tool calls, (6) SDK yields a final `ResultMessage` — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **A "turn" is one pass through the loop**: Claude produces output; if it includes tool calls, the SDK executes them and feeds results back automatically without yielding control to application code. Turns continue until Claude produces output with no tool calls. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **What ends a turn**: Claude returning a response with no tool calls terminates the loop. The SDK then emits a `ResultMessage`. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **What ends the whole session**: either Claude finishing normally (`subtype: "success"`), or hitting `max_turns`, `max_budget_usd`, or an error interrupt. Result subtypes: `success`, `error_max_turns`, `error_max_budget_usd`, `error_during_execution`, `error_max_structured_output_retries`. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Max turns (`max_turns` / `maxTurns`)**: optional cap on number of turns. Without limits "the loop runs until Claude finishes on its own." Count each turn with tool calls plus one for the final text-only response; the final turn counts. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Max budget (`max_budget_usd` / `maxBudgetUsd`)**: alternative cap; stops the loop when estimated spend hits the threshold. Subagent spend counts toward the total. The response that hits the cap still completes; leave headroom. Requires Claude Code v2.1.217 or later. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- The SDK runs **the same execution loop that powers Claude Code** — both the interactive CLI and the Agent SDK share the same underlying agentic loop. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- The Agent SDK is available in **Python** (`claude_agent_sdk`) and **TypeScript** (`@anthropic-ai/claude-agent-sdk`). Both bundle the Claude Code binary; most installs need no separate Claude Code install. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)

### Inferences
- The turn model means tool execution is entirely inside the agent harness: application code only sees `AssistantMessage` / `UserMessage` events streaming out; it does not orchestrate individual tool calls.
- The "verify results" phase is not a separate API hook — it is Claude deciding, after receiving tool results, to run additional verification tools (e.g. re-running tests with `Bash`).

### Gaps
- The exact internal implementation of the "evaluation" step (how the model's response is parsed to identify tool calls vs. final text) is not documented in public primary sources; Anthropic describes the external behavior but not the parsing logic.

---

## Wire API: thinking blocks, adaptive thinking, interleaved thinking

### Takeaway
Thinking arrives as `thinking` content blocks before `text` blocks in the Messages API response. Modern models (Claude 4.7 and later) use adaptive thinking (`type: "adaptive"`) with effort levels; the older fixed-budget `budget_tokens` approach is deprecated for 4.6 models and rejected (400 error) for 4.7 and later. Interleaved thinking (reasoning between tool calls within one assistant turn) is automatic on adaptive-thinking models.

### Cited Findings

**Block structure**
- Each thinking block contains `type: "thinking"`, a `thinking` field (summarized text or empty), and a `signature` field (encrypted full reasoning). The `signature` is an opaque, encrypted copy of the full reasoning that must be passed back unchanged in multi-turn / tool-use conversations. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **You never see raw chain of thought.** The `thinking` field always contains a *summary* of Claude's reasoning, not the raw text. No `display` setting returns the raw chain of thought; only Anthropic Sales can grant raw access. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **`redacted_thinking` blocks**: when portions of reasoning are safety-redacted, the API returns `redacted_thinking` blocks with a `data` field (encrypted, opaque). These must also be passed back unchanged. Code that filters on `block.type == "thinking"` silently drops them and breaks the multi-turn protocol. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)

**Adaptive thinking (current recommended mode)**
- `thinking: {type: "adaptive"}`: Claude determines whether and how much to think on each request. Required on Claude 4.8, 4.7; default (no config needed) on Claude 5 and later. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- Effort levels (`output_config: {effort: "low" | "medium" | "high" | "xhigh" | "max"}`) replace `budget_tokens` as the depth control. Default effort is `"high"` on most models; `"medium"` on Claude Opus 5.5 and Haiku 5.5. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop); [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- Under adaptive thinking, **interleaved thinking is automatic** — no beta header required. — [Extended thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/extended-thinking)

**Extended thinking (legacy, deprecated)**
- `thinking: {type: "enabled", budget_tokens: N}`: fixed token budget. Minimum 1,024 tokens; `budget_tokens` must be less than `max_tokens` (except in interleaved mode). — [Extended thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/extended-thinking)
- **Deprecated on Claude Opus 4.6 and Sonnet 4.6**; rejects with a 400 error on Claude 4.7 and later. — [Extended thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/extended-thinking)
- Interleaved thinking in manual mode requires the `interleaved-thinking-2025-05-14` beta header on Claude Opus 4.5, Sonnet 4.5, etc. Claude Opus 4.6 has no manual-mode interleaving at all; must switch to `type: "adaptive"`. — [Extended thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/extended-thinking)

**Interleaved thinking (between tool calls)**
- With interleaved thinking, thinking blocks appear *between* tool calls within a single assistant turn — Claude can reason about each tool result before deciding what to do next. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **Automatic on adaptive-thinking models**: Claude Fable 5.2, Mythos 5.2, Fable 5.1, Mythos 5.1, Fable 5, Mythos 5, Opus 5.5, Opus 5, Sonnet 5.5, Opus 4.8, Opus 4.7. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **A tool-use loop is one assistant turn.** From the model's perspective, an assistant turn ends only when Claude completes its full response (possibly multiple tool calls + results). You cannot toggle thinking mid-turn. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **`between_tools` mode** (Claude Sonnet 5.5 only): turns off up-front thinking but keeps progress updates between tool calls. The lowest thinking setting on that model. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)

**Preserving / replaying thinking blocks**
- **Required within a tool-use turn**: pass thinking blocks back to the API complete and unmodified alongside the `tool_use` block they accompanied. The API uses the `signature` to verify they were generated by Claude. Modified blocks are rejected with a 400 error. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **Model-dependent across turns**: "keep-all models" (Opus 4.5+, Sonnet 4.6+, Haiku 5.5, Fable/Mythos 5.x, etc.) keep prior turns' thinking blocks in context; "last-turn-only models" (earlier Opus/Sonnet, Haiku through 4.5) strip them. The API does the stripping automatically; you don't need to prune. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **API auto-filters thinking on round-trip**: pass all thinking blocks back; the API keeps only the ones the model needs and bills input tokens only for blocks actually shown to Claude. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)

**Display options (thinking visibility)**
- `"summarized"`: thinking blocks contain the summarized reasoning text. Default on Claude Opus/Sonnet 4.6 and earlier. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- `"omitted"` (default on most newer models): thinking blocks returned with an empty `thinking` field; `signature` still present. Reduces streaming latency (server skips streaming thinking tokens). You are still billed for full thinking tokens. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- `"updates"` (beta, requires header `thinking-display-updates-2026-08-18`): reasoning blocks have empty `thinking` field; short *progress updates* between tool calls come back as readable text. For agentic UIs that want status lines. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)

**Progress updates**
- Distinct from interleaved thinking: short notes ("what I just found, what I'm doing next"), each in its own `thinking` block with its own `signature`, sitting immediately before the `tool_use` block they introduce. Available on Fable 5.2, Mythos 5.2, Fable 5.1, Mythos 5.1, Opus 5.5, Sonnet 5.5, Fable 5. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)

**Thinking keywords ("think", "ultrathink")**
- The older "think hard" / "think harder" / "ultrathink" prompt ladder (from an earlier Anthropic post describing a fixed budget ladder) is superseded. The current docs distinguish between prompt text that nudges Claude within its effort setting vs. the `ultrathink` keyword. — [Claude Code changelog](https://code.claude.com/docs/en/changelog) (search result summary, 2026)
- `ultrathink` was **re-introduced** to enable high effort for the next turn; there is a kill switch `CLAUDE_CODE_DISABLE_ULTRATHINK`. Phrases like "think hard" are ordinary prompt text. — [Best practices for Claude Code](https://www.anthropic.com/engineering/claude-code-best-practices) (search result summary, 2026)

### Gaps
- The exact date and version at which `ultrathink` was re-introduced as a keyword (vs. retired) is in the changelog but was not fetched in full detail; the search result summary is treated as secondary.
- The precise mechanics of how adaptive thinking decides "whether and how much to think" on a given request are not disclosed in public docs.

---

## Tool execution: parallel vs serial, permissions, hooks

### Takeaway
Claude can request multiple tool calls in one turn; the SDK runs read-only tools concurrently and state-modifying tools sequentially. Permission modes (six levels) gate whether tool calls execute automatically or require approval. Hooks intercept the loop at named events without consuming context window space.

### Cited Findings

**Parallel vs. serial execution**
- **Read-only tools** (`Read`, `Glob`, `Grep`, MCP tools marked `readOnlyHint: true`) run **concurrently** when Claude requests multiple calls in a single turn. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **State-modifying tools** (`Edit`, `Write`, `Bash`) run **sequentially** to avoid conflicts. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- Custom tools default to **sequential**; set `readOnlyHint: true` in annotations to enable parallel execution. Both Python and TypeScript SDKs use this field name from the MCP SDK. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)

**Permission modes**
Six named modes (SDK: `permission_mode` / `permissionMode`):
1. `"default"`: unapproved calls trigger a `canUseTool` callback; no callback = deny.
2. `"acceptEdits"`: auto-approves file edits and common filesystem commands (`mkdir`, `touch`, `mv`, `cp`) inside working directories.
3. `"plan"`: Claude explores and plans; edits go to `canUseTool` even when an allow rule matches.
4. `"dontAsk"`: never prompts; pre-approved and no-approval-needed calls run; everything else is denied. For headless agents.
5. `"auto"`: a model classifier reviews shell commands and network requests and allows/blocks each one. Available on Pro/Max/Ultra/Team plans (some versions). Built-in starting mode for interactive terminal and VS Code sessions on Claude Code v2.1.283+.
6. `"bypassPermissions"`: runs all tool calls without asking, including those not in `allowedTools`. TypeScript also requires `allowDangerouslySkipPermissions: true`. Cannot be used as root on Unix. For CI/containers.
— [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop); [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)

**Hooks — the loop interception model**
- Hooks run in the **application process**, not inside the agent's context window; they consume no context tokens. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- SDK hooks are callback functions; CLI hooks are shell commands. Settings hooks (from settings files) fire when `settingSources` is enabled. — [Intercept and control agent behavior with hooks](https://code.claude.com/docs/en/agent-sdk/hooks)

| Hook event | When it fires | Can block? | Notes |
|---|---|---|---|
| `PreToolUse` | Before a tool executes | Yes (exit code 2 / reject) | Validate inputs, block dangerous commands |
| `PostToolUse` | After a tool returns | No (tool already ran) | Exit code 2 shows stderr to Claude |
| `UserPromptSubmit` | When a prompt is sent | — | Inject additional context |
| `Stop` | When the agent finishes | Can feed reason to continue | Does not fire on user interrupts; API errors trigger `StopFailure` instead |
| `SubagentStart` | When a subagent spawns | — | — |
| `SubagentStop` | When a subagent finishes | Can prevent stop | Matcher filters on agent type |
| `PreCompact` | Before context compaction | — | Receives `trigger: "manual" | "auto"`; use to archive full transcript |

— [Intercept and control agent behavior with hooks](https://code.claude.com/docs/en/agent-sdk/hooks); [Hooks reference — code.claude.com](https://code.claude.com/docs/en/hooks)

- The TypeScript SDK includes additional events not yet in Python, including `PostToolBatch`, `StopFailure`, and `PermissionDenied`. — search result summary citing [Agent SDK reference - TypeScript](https://docs.claude.com/en/api/agent-sdk/typescript)
- Hooks support in agent **frontmatter**: agents can define `PreToolUse`, `PostToolUse`, and `Stop` hooks scoped to the agent's lifecycle. — [Create custom subagents — code.claude.com](https://code.claude.com/docs/en/sub-agents)

### Gaps
- Exact documentation of the TypeScript-only hook events (`PostToolBatch`, `StopFailure`, `PermissionDenied`) was not fetched from the TypeScript reference; the claim comes from a search result summary (treat as secondary).

---

## Planning: plan mode, task tools, system-reminder injections

### Takeaway
Plan mode (Shift+Tab or `/plan`) is a formal loop state where Claude explores and proposes without editing files. Task tracking tools (`TaskCreate`, `TaskUpdate`, `TaskGet`, `TaskList`) replaced the older `TodoWrite` on most recent models, though `TodoWrite` can be re-enabled via environment variable.

### Cited Findings
- **Plan mode** (`"plan"` permission mode): Claude explores and proposes a plan; edits go to `canUseTool` callback even when allow rules match. Can be entered with `Shift+Tab` or the `/plan` command (which accepts an optional description argument). — [Choose a permission mode](https://code.claude.com/docs/en/permission-modes) (search result summary)
- **Ultraplan** was a preview feature that is no longer available; plan mode is the remaining planning path. — [Ultraplan is no longer available](https://code.claude.com/docs/en/ultraplan)
- **Task tracking tools**: `TaskCreate`, `TaskUpdate`, `TaskGet`, `TaskList` are the current tools; `TodoWrite` is disabled by default in favor of these on recent models (Opus 4.8, Sonnet 5, Fable 5, Mythos 5, and later). Re-enable `TodoWrite` via `CLAUDE_CODE_ENABLE_TODO_TOOLS=1` or set `CLAUDE_CODE_ENABLE_TASKS=0` to get legacy `TodoWrite`. — [Tools reference](https://code.claude.com/docs/en/tools-reference); [Claude Code changelog](https://code.claude.com/docs/en/changelog)
- **System-reminder injections mid-loop**: Claude Code adds its own context to the conversation alongside user messages (called "system reminders" in the docs): CLAUDE.md files, output style instructions, a note if a file Claude edited has changed on disk, and commit/PR attribution lines. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- System-reminder content cannot be authored by the user (it is harness-injected), but can be controlled via settings (`attribution`, `includeGitInstructions`). — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)

### Gaps
- The exact mechanism by which task tool state (the task list) is maintained within the context window vs. external storage is not documented in the pages fetched.

---

## Subagents: Task/Agent tool, isolated context windows, background agents

### Takeaway
Claude Code's `Agent` tool (also `TaskCreate` / `Skill` for specific delegation patterns) spawns subagents with fully isolated context windows. Subagents run as separate processes, can run in background, and return only their final result to the parent — keeping the parent's context lean.

### Cited Findings
- The `Agent` tool spawns subagents. Each subagent has its own **isolated context window** and returns only its final response to the orchestrator; the subtask transcript does not appear in the parent context. — [Building agents with the Claude Agent SDK — claude.com/blog](https://claude.com/blog/building-agents-with-the-claude-agent-sdk)
- Built-in orchestration tools: `Agent`, `Skill`, `AskUserQuestion`, `TaskCreate`, `TaskUpdate`. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Subagent budget**: subagent spend counts toward the parent's `max_budget_usd` cap. When the cap is hit, spawning another subagent fails with "Budget limit reached" and running background subagents stop. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Fork subagent**: a "fork" subagent starts with a copy of the parent conversation; a standard subagent starts fresh. Either way, the subagent's tool calls stay out of the parent's context. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **Effort level per subagent**: set `effort` in the top-level `query()` options for the session, or per subagent with the `effort` field on `AgentDefinition` to override the session level. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Tool scoping for subagents**: use the `tools` field on `AgentDefinition` to scope subagents to the minimum tool set they need, to reduce context overhead. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Parallelization**: "you can spin up multiple subagents to work on different tasks simultaneously." — [Building agents with the Claude Agent SDK — claude.com/blog](https://claude.com/blog/building-agents-with-the-claude-agent-sdk)
- **Managed Agents**: a separate Anthropic-hosted product where Anthropic runs the loop in a managed sandbox. Thinking is always on (adaptive); model and thinking configuration are managed by the platform (the agent definition has no `thinking` field). Manual extended thinking is not available on Managed Agents. — [Extended thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/extended-thinking); [Scaling Managed Agents with stable interfaces — anthropic.com](https://www.anthropic.com/engineering/managed-agents)

### Gaps
- The exact wire protocol between the parent process and subagent process (Unix socket, pipe, HTTP, etc.) is not documented publicly.

---

## Context management: compaction, CLAUDE.md, prompt caching, memory

### Takeaway
Context is a single accumulating window per session; it never resets between turns. Claude Code manages it via automatic compaction (summarizing old history), prompt caching for stable prefixes (system prompt, tool definitions, CLAUDE.md), and an auto-memory file. Thinking blocks are also billed as context on keep-all models.

### Cited Findings
- **Context does not reset between turns within a session.** Everything accumulates: system prompt, tool definitions, conversation history, tool inputs, tool outputs. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Prompt caching**: content that stays the same across turns (system prompt, tool definitions, CLAUDE.md) is automatically prompt-cached, reducing cost and latency for repeated prefixes. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Auto-compaction**: when the conversation approaches the auto-compact window, the SDK automatically compacts it — summarizing older history, keeping recent exchanges and key decisions. The SDK emits `type: "system", subtype: "compact_boundary"` in the stream when this happens. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **What compaction preserves**: "keeps your most recent exchanges and key decisions intact." Specific instructions from early in the conversation may not survive. Persistent rules belong in CLAUDE.md. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop); [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **Customizing compaction**: add "Summary instructions" (or any header) to CLAUDE.md to tell the compactor what to preserve. Use the `PreCompact` hook to archive the full transcript. Trigger manual compaction by sending `/compact` as a prompt. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **CLAUDE.md**: loaded via `settingSources: ["project"]`; content is re-injected on every request (but prompt-cached). Skills load only their descriptions at session start; full skill content loads only on invocation. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop); [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **Auto memory**: learnings Claude saves automatically as you work (preferences, etc.). First 200 lines or 25KB of `MEMORY.md` load at session start while auto memory is on. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **MCP tool schemas deferred**: by default, only tool names and server instructions consume context until Claude uses a specific tool (via "tool search"). Turning off tool search causes all MCP server schemas to load upfront on every request. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works); [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Thinking blocks in context**: on "keep-all" models (see thinking section), prior-turn thinking blocks remain in context and are billed as input tokens. On "last-turn-only" models, the API strips them on the next non-tool-result user message. — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **Thrashing protection**: if a single file or tool output is so large that context refills immediately after each compaction, Claude Code stops auto-compacting after a few attempts and shows an error. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **Session continuity**: capture `ResultMessage.session_id` to resume later; full context from previous turns is restored. Sessions can also be forked (`--fork-session` / `/branch`). — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)

### Gaps
- The exact token threshold that triggers auto-compaction (the "auto-compact window") is noted as configurable but the default value was not retrieved from the docs in this session.

---

## Mid-turn user input: message queueing, interrupts, steering

### Takeaway
Users can interrupt or steer the loop mid-execution without starting over. Esc cancels the current tool call; a typed message during tool execution is queued and delivered when tool calls finish, before Claude's next decision.

### Cited Findings
- **Esc interrupt**: pressing Esc stops Claude immediately. The running tool call is canceled and Claude waits for the next instruction. Queued messages are sent next. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **Message queueing**: typing a message and pressing Enter while Claude is running tool calls queues it. Claude reads the queued message as soon as tool calls finish, within the same turn, and adjusts before its next step. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **Streaming input mode**: in the SDK's streaming input session, a message still queued when a turn ends at the max-turns limit stays queued; a new turn is started for it and the max-turns count restarts. The budget total keeps accumulating. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Conversational iteration**: "When the first attempt isn't right, you don't start over. You iterate." The design principle is explicitly conversation-based. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)

### Gaps
- The exact timing of when a queued message is inserted into the context (before or after the current tool result) is described qualitatively but not with a precise API-level example in the fetched docs.

---

## Headless mode (claude -p), stream-json, long-running/background loops

### Takeaway
Headless / non-interactive operation is the primary use case for `dontAsk` and `bypassPermissions` permission modes. The Agent SDK's single-shot `query()` supports CI/container usage directly. Stream-json output is available via the SDK's streaming message protocol.

### Cited Findings
- **`dontAsk` mode**: "Never prompts. Tools pre-approved by permission rules run… Every call that would otherwise prompt is denied. For the list, see Don't ask mode." Use case: "Headless agents with nobody to approve calls." — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **`bypassPermissions` mode**: runs tool calls without asking for approval, including those not in `allowedTools`. Requires `allowDangerouslySkipPermissions: true` in TypeScript. Cannot be used as root on Unix. Use only in isolated environments. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Stream events**: the SDK yields `StreamEvent` messages (raw API streaming events: text deltas, tool input chunks) when `includePartialMessages` / `include_partial_messages` is enabled. See [Stream responses](https://code.claude.com/docs/en/agent-sdk/streaming-output) (fetched page not retrieved; linked from agent loop page). — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Background subagents**: "The subagents it starts run in the background by default." — search result summary citing [Claude Code auto mode — anthropic.com/engineering](https://www.anthropic.com/engineering/claude-code-auto-mode)
- **GitHub Actions / CI usage**: Claude Code can be used in CI/CD pipelines. — [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works)
- **Result message on error**: a session crash emits a final `error_during_execution` result and the process exits. Cost fields may be zeroed. `stop_reason` is `null`. — [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop)
- **Long-running agents**: the C compiler case study ran "one continuous session across the whole build, with the Claude Agent SDK's automatic compaction handling context growth." — search result citing [Building a C compiler with parallel Claudes](https://www.anthropic.com/engineering/building-c-compiler)

### Gaps
- The `-p` / `--print` flag behavior (single-shot non-interactive invocation from the CLI, as opposed to the SDK `query()`) was not retrieved from a dedicated docs page in this session; the headless mode docs page (code.claude.com/docs/en/headless-mode) returned a 404.

---

## Anthropic's stated design philosophy

### Takeaway
Anthropic consistently advocates for simple loops with model-driven control flow: start with single LLM calls, add agent loops only when needed, prefer agentic search (tools + grep) over RAG, and use composable tool-based patterns rather than frameworks that hide the loop.

### Cited Findings
- **Simple loop, model-driven control flow**: "We recommend finding the simplest solution possible, and only increasing complexity when needed." Many tasks need only a single LLM call. Successful teams used simple, composable patterns rather than heavy frameworks. — [Building effective AI agents — anthropic.com/research](https://www.anthropic.com/research/building-effective-agents)
- **Agents for open-ended tasks**: agents suit tasks where the number of steps can't be predicted or hardcoded. Agents cost more and can compound errors; use sandboxed testing and guardrails. — [Building effective AI agents — anthropic.com/research](https://www.anthropic.com/research/building-effective-agents)
- **Framework skepticism**: "Begin with direct LLM API calls. Frameworks can hide prompts and responses behind abstraction layers, which makes debugging harder." — [Building effective AI agents — anthropic.com/research](https://www.anthropic.com/research/building-effective-agents)
- **Agentic search over RAG**: the filesystem is treated as information that can be loaded into context using tools like `grep` and `tail`. Agentic search is preferred over chunking/embedding because it is more accurate and easier to maintain, even if slower. — [Building agents with the Claude Agent SDK — claude.com/blog](https://claude.com/blog/building-agents-with-the-claude-agent-sdk)
- **Core principle for Claude Code**: "giving Claude a computer with the same tools programmers use, so it can work the way a human would." — [Building agents with the Claude Agent SDK — claude.com/blog](https://claude.com/blog/building-agents-with-the-claude-agent-sdk)
- **Verification is central**: rules-based checks (linting), visual feedback (screenshots), and LLM-as-judge for fuzzy criteria. "If you give it something that comes back pass or fail, Claude can close that loop itself." — [Claude Code best practices — anthropic.com/engineering](https://www.anthropic.com/engineering/claude-code-best-practices); [Building agents with the Claude Agent SDK — claude.com/blog](https://claude.com/blog/building-agents-with-the-claude-agent-sdk)
- **Thinking / reasoning as a first-class concern**: "A model that answers in a single pass has to get everything right on the first try: no scratch work, no checking, no changing approach halfway through. For a proof, a tricky bug, or a long agentic task, the first approach is often not the best one." — [Thinking — platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/thinking)
- **Tool design as "Agent-Computer Interface" (ACI)**: "Invest in tool documentation and testing as much as in human-computer interfaces." Making mistakes harder to commit (e.g., requiring absolute file paths) removed a whole class of errors. — [Building effective AI agents — anthropic.com/research](https://www.anthropic.com/research/building-effective-agents)
- **Stopping conditions**: "Include stopping conditions, such as a maximum number of iterations, to keep control." — [Building effective AI agents — anthropic.com/research](https://www.anthropic.com/research/building-effective-agents)
- **Loop engineering post**: Anthropic published a blog post titled "Loop engineering: getting started with loops" covering turn-based, goal-based, and proactive loop designs. — linked from [How the agent loop works](https://code.claude.com/docs/en/agent-sdk/agent-loop), URL: `https://claude.com/blog/getting-started-with-loops`

### Gaps
- The "How we built Claude Code" post (or equivalent engineering retrospective) was referenced in search results but was not fetched as a full article in this session. Claims about its content are from search result summaries only.
- The "Effective context engineering for AI agents" and "Harness design for long-running apps" posts appeared in search results; their content was not fetched.
