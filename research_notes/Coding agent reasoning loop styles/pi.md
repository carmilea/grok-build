# pi Coding Agent — Reasoning Loop Style

Sources verified as of 2026-12-04. The repo moved from `badlogic/pi-mono` → `earendil-works/pi` in April 2026 when Mario Zechner joined Earendil. npm packages moved from `@mariozechner/pi-coding-agent` → `@earendil-works/pi-coding-agent`; the old name is deprecated.

---

## Agent Loop Location and Shape

### Takeaway
The core loop lives in `packages/agent/src/agent-loop.ts` as a double-nested `while(true)` / `while(hasMoreToolCalls)` structure. It emits a typed `AgentEvent` stream covering agent, turn, message, and tool-execution lifecycle. There is no max-step limit.

### Cited Findings

- **Loop file**: `packages/agent/src/agent-loop.ts` in repo `earendil-works/pi`. The module exports `agentLoop()`, `agentLoopContinue()`, `runAgentLoop()`, `runAgentLoopContinue()`, and `runToolCall()`. — [Source (GitHub, earendil-works/pi, 2026)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Outer loop shape** (`runLoop`): An outer `while(true)` handles follow-up messages. An inner `while(hasMoreToolCalls || pendingMessages.length > 0)` processes tool calls and steering messages. Each inner iteration calls `streamAssistantResponse()` which calls the configured `streamFunction` (the pi-ai `streamSimple` API). — [Source (agent-loop.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **AgentEvent union type** (from `packages/agent/src/types.ts`):
  ```
  agent_start | agent_end(messages)
  turn_start | turn_end(message, toolResults)
  message_start(message) | message_update(message, assistantMessageEvent) | message_end(message)
  tool_execution_start(toolCallId, toolName, args)
  tool_execution_update(toolCallId, toolName, args, partialResult)
  tool_execution_end(toolCallId, toolName, result, isError, durationMs?)
  ```
  — [Source (types.ts, earendil-works/pi)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **`message_update.assistantMessageEvent`** carries the raw provider event, one of: `text_start`, `text_delta`, `text_end`, `thinking_start`, `thinking_delta`, `thinking_end`, `toolcall_start`, `toolcall_delta`, `toolcall_end`. This propagates live streaming content to UIs. — [Source (agent-loop.ts, `streamAssistantResponse`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Extension-level event surface** (above the low-level `AgentEvent`, from pi-coding-agent's extension API): includes `project_trust`, `session_start`, `resources_discover`, `before_agent_start`, `context`, `context_with_system`, `before_provider_headers`, `before_provider_request`, `after_provider_response`, `provider_stream_event`, `turn_start`, `turn_end`, `message_end`, `tool_call`, `tool_result`, `input`, `user_bash`, `model_select`, `thinking_level_select`, `session_before_switch`, `session_before_fork`, `session_before_compact`, `session_before_tree`, `session_shutdown`, `agent_before_settle`, `agent_settled`. — [Source (packages/coding-agent/docs/extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **`agent_end` ≠ idle**: "agent_end does not mean Pi is idle, since more work may follow. `agent_before_settle` is the last point where an extension can add entries or request one continuation. `agent_settled` is notification-only and signals that Pi will not run again automatically." — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **Package structure** (monorepo `earendil-works/pi`): `packages/ai` → `@earendil-works/pi-ai` (unified multi-provider LLM API); `packages/agent` → `@earendil-works/pi-agent-core` (agent runtime); `packages/coding-agent` → `@earendil-works/pi-coding-agent` (interactive CLI + SDK); `packages/tui` → pi-tui; `packages/durable` → pi-durable; `packages/chord` → Chord (cross-process object runtime). — [Source (github.com/earendil-works/pi README)](https://github.com/earendil-works/pi)

### Inferences
- The double-loop structure (outer for follow-up, inner for tool calls) means user messages can be processed at two distinct injection points (see Section 3), giving the caller control over whether a message interrupts a running turn or waits for it to finish.
- The gap between `agent_end` and `agent_settled` is significant for callers building UIs: a low-level run ending does not mean the session is done.

### Gaps
- The exact shape of `streamFunction` → `AssistantMessageEventStream` at the pi-ai level (how `thinking_start/delta/end` events are produced per-provider) was not fully fetched; the compat schema was consulted but not the per-provider adapter implementations.

---

## Turn / Loop Termination

### Takeaway
The loop self-terminates when the model returns no tool calls and no queued messages remain. There is deliberately no max-step limit. Hard stops occur on `error`/`aborted` stop reasons or via the `finishTurn` callback.

### Cited Findings

- **No max-step limit**: "No max-steps or similar limit is exposed, because the author never found a use case for one." — [Source (mariozechner.at blog, 2025-11-30)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Normal stop condition** (from source): inner loop exits when `hasMoreToolCalls === false` AND `pendingMessages.length === 0`. The outer loop then calls `getFollowUpMessages()`. If that returns empty and `explicitContinuation` is false, `break` exits both loops and `agent_end` is emitted. — [Source (agent-loop.ts, `runLoop`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Hard stops**: if `message.stopReason === "error"` or `"aborted"`, the loop emits `turn_end` and `agent_end` immediately, without polling queues. — [Source (agent-loop.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Token-limit guard**: if `message.stopReason === "length"` (output hit token limit), ALL tool calls in that message are failed with the error "Tool call X was not executed: the response hit the output token limit, so its arguments may be truncated. Re-issue the tool call with complete arguments." The loop continues to allow the model to retry. — [Source (agent-loop.ts, `failToolCallsFromTruncatedMessage`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **`finishTurn` callback** (on `AgentLoopConfig`): called after each turn's assistant message and tool results, before `turn_end`. Returns `{action: "end"}` (force stop) | `{action: "continue"}` (force one more request with current context, even without tool calls or pending messages) | `undefined` (normal scheduling). Error/aborted responses are always hard exits regardless of this callback. — [Source (types.ts, `FinishTurn`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **Tool `terminate` hint**: if ALL finalized tool calls in a batch set `result.terminate === true`, `shouldTerminateToolBatch()` returns true, `hasMoreToolCalls` becomes false for that turn, and the inner loop exits after processing those results. — [Source (agent-loop.ts, `shouldTerminateToolBatch`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **`explicitContinuation`**: if `finishTurn` returns `{action: "continue"}` and there are no tool calls or pending messages, the outer loop runs one more context-only iteration (no new messages injected, just another provider request). — [Source (agent-loop.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

### Inferences
- The token-limit guard prevents silent partial-argument execution, which is a correctness-focused design choice — the model is told to retry rather than silently executing truncated calls.
- The `terminate` hint on individual tool results gives tools a way to signal "stop after this batch" without an error, useful for clean tool-requested exits.

### Gaps
- None identified for this question; the source code is fully legible on this point.

---

## Steering vs Follow-up Message Queues

### Takeaway
Two distinct injection mechanisms exist: **steering** (injects mid-run after current tool calls, before next LLM call) and **follow-up** (injects only when the agent would otherwise stop). Both are controlled by callbacks on `AgentLoopConfig`. Queue modes (`"all"` or `"one-at-a-time"`) control how many messages are drained per injection point.

### Cited Findings

- **`getSteeringMessages()`**: polled after each turn's tool calls complete, unless `finishTurn` ends the run. If messages are returned, they are injected before the next LLM request. Tool calls from the current assistant turn are NOT skipped when steering is injected. — [Source (types.ts, `AgentLoopConfig`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **Steering at start**: steering is also polled at the beginning of `runLoop` before the first request ("Check for steering messages at start (user may have typed while waiting)"). — [Source (agent-loop.ts, comment)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **`getFollowUpMessages()`**: polled only when the agent has no more tool calls and no steering messages. If messages are returned, `pendingMessages` is set and the outer loop iterates again. — [Source (types.ts, `AgentLoopConfig`; agent-loop.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **`QueueMode` type**: `"all"` (drain and inject every queued message at once) | `"one-at-a-time"` (inject oldest only, rest stay queued for later drain points). — [Source (types.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **Re-poll after long preparation**: "Preparation can be long-running (for example, compaction). Pick up steering queued while it ran. Only poll again if the earlier poll returned nothing; otherwise one-at-a-time mode would deliver two messages in this turn." — [Source (agent-loop.ts, comment)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Busy state**: "Pi counts as busy from the start of a run, so messages sent during startup join that run." — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **SDK-level API** (`AgentSessionRuntime`): `steer()` queues as steering (injects after current tool calls); `followUp()` queues as follow-up (injects after all pending work). Both return `"queued"` or `"handled"`. — [Source (packages/coding-agent/docs/sdk.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/sdk.md)

### Inferences
- The separation of steering vs follow-up is a clean primitive for two common use cases: "user typed while agent was busy" (steering = interrupt current run flow) vs "user submitted next task" (follow-up = queue until current task done).
- The re-poll guard after compaction preparation prevents double-delivery in one-at-a-time mode.

### Gaps
- The exact extension hook (`input` event) for intercepting user input before it reaches the queue was not fully traced; `input` and `user_bash` can intercept `!` commands but the full intercept semantics for steering vs follow-up weren't detailed in available docs.

---

## Tool Execution Model

### Takeaway
Default execution is parallel: tool calls are preflighted (validated + `beforeToolCall` hook) sequentially, then executed concurrently. Sequential mode is opt-in globally or per-tool. The deliberate four-tool baseline (read, write, edit, bash) with no MCP or sub-agents is a principled context-economy decision.

### Cited Findings

- **Default mode: parallel** (from `types.ts`, `ToolExecutionMode`): "preflight tool calls sequentially, then execute allowed tools concurrently; emit `tool_execution_end` in tool completion order after each tool is finalized, then emit tool-result message artifacts later in assistant source order." — [Source (types.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **Sequential activation**: either `toolExecution: "sequential"` on `AgentLoopConfig`, or `executionMode: "sequential"` on individual `AgentTool`. If ANY tool in a batch requires sequential, the entire batch runs sequentially. — [Source (agent-loop.ts, `executeToolCalls`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Tool lifecycle** (from source): `tool_execution_start` → argument preparation (`tool.prepareArguments`) → schema validation (TypeBox + AJV) → `beforeToolCall` hook → execute (`tool.execute`) → streaming updates via `tool_execution_update` → `afterToolCall` hook → `tool_execution_end` → `message_start`/`message_end` for tool result message. — [Source (agent-loop.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Skipped calls**: unknown tools and invalid arguments skip `tool_call` extension hook, return immediate error result. Blocked calls skip execution and `tool_result`. All calls still receive `tool_execution_end`. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **Nested tool calls**: events can carry `parentToolCallId` when one tool calls another; `runToolCall()` is exported specifically for this so hooks (e.g. permission checks) apply to nested calls too. — [Source (agent-loop.ts, `RunToolCallOptions`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Tool result duality**: each tool returns `content[]` (sent to the model) and `details` (for UI only). Tools can also return `structuredContent` (typed machine-readable, not sent to model) and image attachments. — [Source (types.ts, `AgentToolResult`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **Minimal default toolset**: `read`, `write`, `edit`, `bash`. `grep`, `find`, `ls` exist but are disabled by default. — [Source (mariozechner.at blog, 2025-11-30)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **MCP omitted**: MCP tool descriptions consume context disproportionately. Playwright MCP = 21 tools ≈ 13.7k tokens; Chrome DevTools MCP = 26 tools ≈ 18k tokens; together 7–9% of context window before work starts. Alternative: `mcporter` wraps MCP servers as CLI tools the model calls via bash. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Sub-agents omitted**: "poor visibility." Alternative: `pi --print` via bash, with output visible to the user. For context gathering, a separate session that produces an artifact for a fresh session is recommended. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Plan mode omitted**: plans live in files (`PLAN.md`) that can be edited collaboratively and versioned. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Todos omitted**: add state the model must track. Alternative: `TODO.md` with checkboxes. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Background bash omitted**: process-tracking complexity. Alternative: tmux. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Progressive disclosure philosophy**: instead of loading all tool descriptions upfront (MCP pattern), pi exposes CLI tools whose documentation is read on demand by the agent. — [Source (mariozechner.at blog); confirmed in Armin Ronacher's review (lucumr.pocoo.org, 2026-01-31)](https://lucumr.pocoo.org/2026/1/31/pi/)

- **File mutation queue**: custom tools that write files should use `withFileMutationQueue()` to avoid races with built-in `edit` and `write`. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

### Inferences
- The parallel-by-default + sequential-opt-in model is correct for a minimal toolset where the common case (read multiple files) benefits from concurrency, but specific tools (file writes) need serialization.
- The "no MCP" position is quantitatively grounded (token budget), not ideological — the mcporter escape hatch preserves compatibility without defaulting to it.

### Gaps
- Partial tool result streaming ("tool result streaming is not yet supported" per blog, "bash output with ANSI sequences" is the motivating case) — unclear whether this was added in later versions.

---

## Reasoning / Thinking Handling in pi-ai

### Takeaway
pi-ai exposes a provider-neutral `ThinkingLevel` scale (`off` through `max`) that maps to each provider's native reasoning controls. Thinking blocks are stored in `AssistantMessage` and replayed to the same provider; cross-provider handoffs convert encrypted signatures to `<thinking>`-tagged text with acknowledged fidelity loss. The loop records the requested thinking level on each completed `AssistantMessage`.

### Cited Findings

- **`ThinkingLevel` type** (from `packages/agent/src/types.ts`): `"off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"`. Note: `"xhigh"` and `"max"` supported only by selected model families; model metadata exposes `ModelThinkingLevel` to detect support. — [Source (types.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **Storage on `AssistantMessage`**: `thinkingLevel` is recorded on each completed assistant message via `Object.assign(await response.result(), { thinkingLevel: config.reasoning ?? "off" })` in `streamAssistantResponse()`. — [Source (agent-loop.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Streaming thinking events** (forwarded via `message_update`): `thinking_start`, `thinking_delta`, `thinking_end`. These propagate live thinking content to UIs. — [Source (agent-loop.ts, `streamAssistantResponse` switch statement)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Extension control**: extensions can read or set the level with `pi.getThinkingLevel()` and `pi.setThinkingLevel()`. Changes come from settings, a keybinding, or the API. `thinking_level_select` extension event fires on changes or clamping. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **`prepareNextTurn` can change thinking level**: `AgentLoopTurnUpdate.thinkingLevel` allows per-turn thinking level changes (e.g. compaction turns may use a different level). — [Source (types.ts, `AgentLoopTurnUpdate`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **Cross-provider thinking format matrix** (from `packages/ai/src/providers/compat-schema.ts`): `thinkingFormat` controls wire format per provider:
  - `"openai"` → `reasoning_effort`
  - `"openrouter"` → `reasoning.effort`
  - `"deepseek"` / `"ant-ling"` → `thinking.type` + `reasoning_effort` when supported
  - `"together"` → `reasoning.enabled` + `reasoning_effort` when supported
  - `"baseten"` → configurable `chat_template_args` + `reasoning_effort`
  - `"zai"` → `thinking.type`
  - `"qwen"` → top-level `enable_thinking`
  - `"qwen-chat-template"` → `chat_template_kwargs.enable_thinking` + `preserve_thinking`
  - `"string-thinking"` → top-level `thinking`
  — [Source (compat-schema.ts, earendil-works/pi)](https://github.com/earendil-works/pi/blob/main/packages/ai/src/providers/compat-schema.ts)

- **Encrypted signatures (Anthropic)**: `allowEmptySignature` compat option — whether to replay empty thinking signatures instead of converting thinking to text. Used when Anthropic's signed thinking blobs are present but empty (e.g. after context switch). — [Source (compat-schema.ts)](https://github.com/earendil-works/pi/blob/main/packages/ai/src/providers/compat-schema.ts)

- **`requiresThinkingAsText`** compat option: whether thinking blocks must be converted to text blocks with `<thinking>` delimiters. Auto-detected from URL; can be explicitly set for custom endpoints. — [Source (compat-schema.ts)](https://github.com/earendil-works/pi/blob/main/packages/ai/src/providers/compat-schema.ts)

- **`supportsReasoningReplay`** compat option: whether prior assistant message reasoning blocks are sent back. Generated catalog disables this for Kimi K3 models (fail on Converse when replayed). — [Source (compat-schema.ts)](https://github.com/earendil-works/pi/blob/main/packages/ai/src/providers/compat-schema.ts)

- **`forceAdaptiveThinking`**: force Anthropic's adaptive thinking format (`thinking.type: adaptive` + `output_config.effort`) regardless of model ID. For custom Anthropic-compatible endpoints. — [Source (compat-schema.ts)](https://github.com/earendil-works/pi/blob/main/packages/ai/src/providers/compat-schema.ts)

- **Budget type**: `ThinkingBudgets` interface defines per-level token budgets: `minimal?`, `low?`, `medium?`, `high?`. `ThinkingBudget` compat field: `"thinking_token_budget"` (vLLM), `"thinking_budget"` (Qwen/DashScope/SGLang), `"thinking_budget_tokens"` (llama.cpp). — [Source (types.ts; compat-schema.ts)](https://github.com/earendil-works/pi/blob/main/packages/ai/src/types.ts)

- **Cross-provider context handoff acknowledged fidelity loss**: "Across providers, Anthropic thinking traces become `<thinking>`-tagged text blocks. Providers also insert signed blobs that must be replayed, which the author describes as a cumbersome transformation pipeline." — [Source (mariozechner.at blog summary)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Aborted reasoning**: an aborted request returns `stopReason: "aborted"` with partial content. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Markdown transformers on thinking blocks**: "Markdown transformers run on thinking blocks by default. Transformers can skip them." — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **`xhigh` / `max` levels**: noted in types.ts, but `compat-schema.ts` shows `ThinkingBudgets` only defines `minimal`, `low`, `medium`, `high`. `xhigh` / `max` likely map to uncapped or provider-maximum budgets for supported families only. — [Source (types.ts; compat-schema.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

### Inferences
- The compat schema is a substantial piece of work covering ~12 provider thinking formats — this is evidence that "unified thinking level" across providers is a first-class design goal of pi-ai, not an afterthought.
- The `requiresThinkingAsText` auto-detection means pi handles provider endpoint routing without user config, but falls back gracefully.

### Gaps
- The exact format of thinking blocks inside `AssistantMessage.content[]` (whether they are a typed `{type: "thinking", thinking: string, signature?: string}` block alongside text and tool-call blocks) was not fetched from `pi-ai/types.ts` or the Anthropic adapter; the compat-schema evidence implies this structure but doesn't show it directly.
- The `"xhigh"` and `"max"` token budget mappings were not found in fetched source; likely in `model-schema.ts` or generated model catalog.

---

## System Prompt Size and Philosophy

### Takeaway
The combined system prompt and tool definitions stay under 1,000 tokens. The philosophy is radical minimalism: frontier models are RL-trained on coding tasks and need no scaffolding. Full prompt observability ("YOLO by default") is a first-class feature; nothing is injected without the user seeing it.

### Cited Findings

- **Under 1,000 tokens total**: "The system prompt and tool definitions together come in under 1,000 tokens." (System prompt alone is "remarkably brief compared to other coding harnesses.") — [Source (mariozechner.at blog, 2025-11-30)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Prompt content**: lists the four tools (`read`, `write`, `edit`, `bash`), gives brief usage guidelines, and points to documentation. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Only AGENTS.md injected**: global `~/.pi/AGENTS.md` and project-level `./AGENTS.md` are appended automatically. No other hidden context. — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Full prompt can be replaced**: users and extensions can replace the entire system prompt. Extensions can inject via `before_agent_start` for a single run. Structured prompt sections and active tools can be changed per-run. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **Rationale**: "Frontier models are heavily RL-trained on coding agents and don't need a long prompt. There does not appear to be a need for 10,000 tokens of system prompt." — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **Observability**: every interaction is inspectable. Sessions use a documented format and support HTML export. The author explicitly criticizes other harnesses for "injecting stuff behind your back that isn't even surfaced in the UI." — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **YOLO mode**: pi runs with full filesystem access and no permission prompts or pre-checks of bash commands. The author argues guardrails are "mostly theater" once an agent can read data, run code, and reach the network. Users who want isolation should containerize. — [Source (mariozechner.at blog); confirmed by pi.dev README](https://github.com/earendil-works/pi)

- **`before_provider_request` ≠ observable**: changes made in this extension hook are NOT reflected in `ctx.getSystemPrompt()` — the hook touches the wire payload, not the session's model of the prompt. This is noted as a known limitation. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

### Inferences
- The "observability" value (nothing hidden) is both a design principle and a debugging affordance — it makes pi easier to reason about, audit, and fork.
- The YOLO mode is the logical conclusion of the observability principle: rather than a fake security layer, transparency + containment is the recommended posture.

### Gaps
- The literal text of the default system prompt was not found in source; the blog describes it qualitatively. It could be fetched from `packages/coding-agent/src/` or the npm package.

---

## Context Management, Compaction, Session Tree, AGENTS.md

### Takeaway
Context management is caller-controlled via `transformContext` / `convertToLlm` callbacks. Sessions are trees (fork/switch/rewind supported). AGENTS.md files are loaded at session start. Compaction is architecturally present but its algorithm and triggers were not documented in available sources.

### Cited Findings

- **`transformContext` callback** (on `AgentLoopConfig`): optional, runs before `convertToLlm`. Receives `AgentMessage[]`, returns modified messages. Intended for context window management (pruning old messages) or external context injection. — [Source (types.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **`convertToLlm` callback** (required on `AgentLoopConfig`): converts `AgentMessage[]` → `Message[]` for LLM. Filters out custom UI-only messages that should not reach the model. Called at every LLM request boundary. — [Source (types.ts)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/types.ts)

- **System messages carry tool declarations**: `declareToolChanges()` in `agent-loop.ts` inserts/updates system messages with `toolsAdded` / `toolsRemoved` fields before each request, so the transcript is always self-consistent on tool state. — [Source (agent-loop.ts, `declareToolChanges`)](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)

- **Session tree**: `SessionManager` owns the entry tree and tracks an active leaf. Branching moves the leaf without deleting abandoned branches. `fork()`, `newSession()`, `switchSession()`, `importFromJsonl()` are on `AgentSessionRuntime`. Each replaces the active session, so existing subscriptions must be rebound. — [Source (packages/coding-agent/docs/sdk.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/sdk.md)

- **Context reconstruction**: "When pi rebuilds model context, it selects the active branch." — [Source (sdk.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/sdk.md)

- **Branching use-case** (Armin Ronacher): "Branch, work on a side task (such as fixing a broken tool) without filling the main context, and rewind, with Pi summarizing the abandoned branch." — [Source (lucumr.pocoo.org, 2026-01-31)](https://lucumr.pocoo.org/2026/1/31/pi/)

- **Compaction events**: `session_before_compact` extension event exists. Session owns compaction state. — [Source (extensions.md; sdk.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **Author report on compaction**: "The author reports running very long sessions — hundreds of exchanges — without compaction. Compaction is planned." — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **AGENTS.md loading**: loaded at session start via `resources_discover` extension event. Global scope (`~/.pi/AGENTS.md`) and project scope (`./AGENTS.md` based on `cwd`). `cwd` determines project resource discovery, context files, session grouping, and tool paths. — [Source (extensions.md; sdk.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/sdk.md)

- **Context approach for sub-task work**: "The author recommends gathering context in a separate session that produces an artifact for a fresh session, rather than sub-agents mid-session." — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

- **In-memory sessions**: `SessionManager.inMemory()` avoids session files for ephemeral use. — [Source (sdk.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/sdk.md)

### Inferences
- The session-tree design (branch/rewind without context pollution) is architecturally equivalent to what other agents do with sub-agents, but kept within a single agent instance and observable via the same event stream.

### Gaps
- Compaction algorithm/triggers: not documented in any available source. The `pi-durable` package (`packages/durable`) likely contains this; not fetched.
- Whether `prepareNextTurn` or `transformContext` is the official hook for triggering compaction from extensions was not confirmed.

---

## Extensibility as an Alternative to Built-in Features

### Takeaway
pi is explicitly designed as a component SDK, not a monolithic tool. Extensions, skills, prompt templates, and the hook pipeline are the primary surface for adding capabilities. The design philosophy is: build what you need in an extension (possibly using the agent itself to write it), rather than waiting for a built-in feature.

### Cited Findings

- **Extension hook pipeline** (full ordered list from extensions.md): `project_trust` → `session_start` → `resources_discover` → `before_agent_start` → (per request: `context` → `context_with_system` → `before_provider_headers` → `before_provider_request` → `after_provider_response` → `provider_stream_event` / `message_*`) → `input` → `user_bash` → `turn_start` → `turn_end` → `message_end` → `tool_call` → `tool_result` → `tool_execution_start` → `tool_execution_end` → `model_select` → `thinking_level_select` → `session_before_switch` → `session_before_fork` → `session_before_compact` → `session_before_tree` → `session_shutdown` → `agent_before_settle` → `agent_settled`. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **Blocking hooks**: `tool_call` can return `{block: true, reason, terminate}`. A handled `input` event and cancelled session operations stop their normal path. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **Mutating hooks**: `tool_call` can change `event.input` before execution. `tool_result` can return patches to content, details, or error status. `before_agent_start` can inject a message or change the system prompt for one run. — [Source (extensions.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/extensions.md)

- **SDK mode**: Import `@earendil-works/pi-coding-agent`, create `AgentSessionRuntime`. Methods: `prompt()` (with template expansion), `steer()`, `followUp()`, `abort()`, `waitForIdle()`, `subscribe()`, `dispose()`. — [Source (sdk.md)](https://raw.githubusercontent.com/earendil-works/pi/main/packages/coding-agent/docs/sdk.md)

- **Skills**: slash commands as markdown templates with argument support (`/skill-name args`). — [Source (pi.dev README / packages/coding-agent/docs/skills.md)](https://github.com/earendil-works/pi)

- **Custom tools from extensions**: `AgentTool<TParameters>` interface. Tools can register from extensions without being in the system prompt at session start. This avoids the cache and consistency problems of always-loaded MCP tools. — [Source (types.ts; lucumr.pocoo.org)](https://lucumr.pocoo.org/2026/1/31/pi/)

- **Hot reload**: extensions support hot reloading, so the agent can write an extension, reload it, test it, and repeat. — [Source (lucumr.pocoo.org, 2026-01-31)](https://lucumr.pocoo.org/2026/1/31/pi/)

- **RPC / JSON modes**: language-independent integration via `--rpc` or `--json` CLI modes. — [Source (pi.dev README)](https://github.com/earendil-works/pi)

- **Self-extensibility philosophy** (Armin Ronacher): "Pi is built on the idea that LLMs are good at writing and running code, so the agent should extend itself instead of relying on downloaded extensions, skills, or MCP servers." — [Source (lucumr.pocoo.org, 2026-01-31)](https://lucumr.pocoo.org/2026/1/31/pi/)

- **Forking encouraged**: "The author is opinionated about contributions and encourages forks for features that don't fit the project's direction." — [Source (mariozechner.at blog)](https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/)

### Inferences
- The hook pipeline covering both blocking and mutating phases at every loop stage is a substantially richer extension surface than most comparable agents. It enables permission systems, audit logging, context injection, and tool redirection as pure extensions.

### Gaps
- The exact format and schema of skills (markdown template syntax, argument binding) was not fetched from `packages/coding-agent/docs/skills.md`.
- The `proxy.ts` file in `packages/agent/src/` (which may implement the RPC/transport proxy) was not inspected.

---

## Notable Downstream Uses and Design Implications

### Takeaway
OpenClaw, one of the fastest-growing GitHub projects of 2026, embeds pi in-process as its agent SDK. This confirms pi's design as an embeddable component, not a standalone CLI. Mario Zechner joining Earendil (April 2026) and the repo migration to `earendil-works/pi` signals ongoing organizational investment.

### Cited Findings

- **OpenClaw embeds pi in-process**: "OpenClaw does not run pi as a subprocess. It imports pi's session class and creates sessions in-process." Integration uses `@earendil-works` packages pinned at version 0.74.0. — [Source (docs.openclaw.ai/pi.md)](https://docs.openclaw.ai/pi.md)

- **Repo migration**: Mario Zechner joined Earendil (public benefit corporation, co-founded by Armin Ronacher) in April 2026 and brought pi to the `earendil-works` org. npm package moved from `@mariozechner/pi-coding-agent` → `@earendil-works/pi-coding-agent`. — [Source (rywalker.com/research/pi; devbytes.co.in)](https://devbytes.co.in/news/earendil-acquires-pi-the-minimal-agent-within-openclaw)

- **Other downstream uses** (Armin Ronacher): Telegram bot, "mom" (Mario Zechner's personal assistant), and OpenClaw all built on pi SDK. — [Source (lucumr.pocoo.org, 2026-01-31)](https://lucumr.pocoo.org/2026/1/31/pi/)

- **Licensing note**: the core agent remains MIT-licensed. Earendil has reserved the right to ship future pi-related components under Fair Source or proprietary licenses. — [Source (rywalker.com/research/pi)](https://rywalker.com/research/pi)

- **OpenClaw growth**: described as one of the fastest-growing GitHub repos; "9K to 195K stars in 66 days (18x faster than Kubernetes)" per one source (reliability uncertain — this is a secondary aggregator blog). — [Source (github.com/rohitg00/awesome-openclaw)](https://github.com/rohitg00/awesome-openclaw)

- **OpenClaw OpenClaw architecture**: pi provides the agent session, tool execution, and streaming infrastructure; OpenClaw wraps it with its own UI, permissions, and workspace management. — [Source (martianlee.github.io/kb/2026-03-11-openclaw-architecture)](https://martianlee.github.io/kb/2026-03-11-openclaw-architecture)

- **What the embedding says about design**: The in-process embedding (import the class, not spawn the binary) was possible because `pi-agent-core` is stateless except through `AgentContext` and `AgentLoopConfig` callbacks — there is no singleton, no global state to initialize. The event stream (`EventStream<AgentEvent, AgentMessage[]>`) is a first-class return value, not a side channel. — [Inference from agent-loop.ts source structure]

### Inferences
- The OpenClaw in-process embedding validates that pi's loop design (pure functions + callback config + typed event stream) was a first-class embeddability goal from the start, not retrofitted.
- The repo move from personal to org ownership signals that pi is now a foundation component rather than a personal project.

### Gaps
- The star-count claim for OpenClaw came from an aggregator blog with no primary source citation; treat as approximate.
- OpenClaw's exact version-pinning strategy (0.74.0 as of some date) may have changed; the docs.openclaw.ai source was available but not fully fetched.
- Whether OpenClaw adds any custom thinking-level controls on top of pi-ai's defaults was not confirmed.
