# Grok CLI / Grok Build — Reasoning Loop Style

All findings below are from the local fork (`carmilea/grok-build`, synced from `xai-org/grok-build` up to upstream v1.0.45) unless explicitly labelled "public docs." The fork is a privacy-hardened derivative; the agent loop itself is unpatched — all 14 fork patches address telemetry, remote-fetch, update, and session-sharing egress, not sampling or reasoning logic.

---

## Main Agent / Turn Loop Shape

### Takeaway
The loop is an event-driven actor architecture: a `ChatStateActor` running in a dedicated tokio task owns all conversation state, while the `SessionActor` drives the sampling loop — a Rust `loop { ... }` with a `continue` for each tool round and a `return` when no tool calls remain or a terminal condition fires.

### Cited Findings

- **ChatStateActor** is a tokio task that serializes all state mutations via an unbounded MPSC channel of `ChatStateCommand` variants. It owns the conversation history, token counters, sampling config, and persistence. It is spawned with `ChatStateActor::spawn(...)` and returns a `ChatStateHandle` for use by the session. — [`crates/codegen/xai-chat-state/src/actor/mod.rs:30–93`]
- The actor's main loop is a biased `tokio::select!` between a cancellation token and an MPSC command receive; it processes commands sequentially, never concurrently. — [`crates/codegen/xai-chat-state/src/actor/mod.rs:97–114`]
- The sampling / agent loop lives in `SessionActor::process_conversation_turn_inner` (traced as `session.process_conversation_turn`). The function is a Rust `loop { ... }` block: each iteration calls the sampler, records the response, executes tool calls, and either `continue`s (more tool calls) or `return`s. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:2615–3726`]
- The entry point from a user message is `SessionActor::handle_turn_input` → `handle_turn_input_inner`, which performs setup (MCP tool prep, interjection injection, slash-command dispatch) and then calls `process_conversation_turn_inner`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:486–545`]
- `handle_prompt` (the `#[cfg(test)]` wrapper) delegates to `handle_turn_input` — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:451–485`]

### Inferences
- The loop is not a state-machine in the FSM sense; it is a straight Rust `loop { ... continue ... }` with guard conditions. The `ChatStateActor` provides the actor/state-machine layer underneath.
- Because the actor processes commands sequentially and the session loop awaits each command before continuing, the conversation is effectively a single-threaded append log from the loop's perspective, even though the runtime is async/multi-thread.

### Gaps
- The exact line ranges for the `loop { ... }` body in `process_conversation_turn_inner` could not be pinned to a single excerpt because the file is large (~4500 lines). The loop starts around line 2707 (variable `identical_tool_calls` is initialized there, which is loop-local).

---

## Turn Termination Conditions

### Takeaway
A turn ends under six distinct conditions: (1) no tool calls in the response, (2) action stationarity (identical repeated tool calls), (3) max-turns limit, (4) user cancellation, (5) content filter / refusal, and (6) output-token-limit retries exhausted. The TodoGate and doom-loop detectors are nudge mechanisms, not hard stops in themselves.

### Cited Findings

- **No tool calls**: when `tool_calls.is_empty()` after a response, the loop runs TodoGate/interjection checks and then executes `return Ok(TurnOutcome::Completed { ... })`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:3623–3726`]
- **Action stationarity**: `identical_tool_calls.run_len >= identical_tool_calls.hard_stop_threshold()` triggers `TurnOutcome::StationarityEnded` or a nudge reminder and `continue`. The nudge path is logged as `shell.turn.action_stationarity_nudge`; the hard stop as `shell.turn.action_stationarity_stop`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:2750–2800`]
- **Max turns**: `self.max_turns` is checked (`if let Some(limit) = self.max_turns`) and returns `TurnOutcome::MaxTurnsReached { limit }`. Logged as "turn ended: max_turns reached". — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:1565–1588`]
- **Doom-loop detection**: server-reported doom-loop signals (`doom_tally`, `x-grok-doom-loop-check` header on the Responses API) are tracked per turn. If `doom_tally.detected()`, telemetry fires `DoomLoopDetected`. If `doom_tally.fired()`, recovery attempts are recorded. The tally is reset at turn start (`*self.doom_loop_turn_tally.lock() = Default::default()`). — [`crates/codegen/xai-grok-sampling-types/src/types.rs:861`; `crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:830, 1627–1655`]
- **Output-token-limit (Length) retries**: `StopReason::Length` with no tool calls triggers `LengthSalvageStep::Continue` (re-samples with a `<system-reminder>` appended) or `LengthSalvageStep::Exhaust`. Tool-calls + Length is handled by `length_salvage_streak` up to `MAX_OUTPUT_TOKEN_LIMIT_RETRIES`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:3488–3619`]
- **TodoGate**: when enabled and the model ends a turn without tool calls but with pending/in-progress todos, a nudge reminder is injected and the loop `continue`s. Fires up to `gate_cfg.max_fires_per_prompt` times before falling through. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/reminders.rs:104–143`; `turn.rs:3627–3678`]
- **Length-continue reminder**: when `StopReason::Length` triggers a salvage continuation, a `ConversationItem::length_continue_reminder` with `SyntheticReason::LengthContinue` is pushed so the actor can pop stranded reminders on the next user message. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:3582–3588`; `actor/mutations.rs:149–172`]

### Inferences
- The design separates "nudge and retry" (TodoGate, action stationarity nudge, length salvage) from "hard stop" (max turns, stationarity hard stop, exhausted retries). The model is given multiple chances to self-correct before the loop exits.

### Gaps
- The exact `max_fires_per_prompt` default and `hard_stop_threshold` for stationarity were not read from source; those values are in types not yet inspected.

---

## Wire APIs Spoken

### Takeaway
Three wire backends are supported: xAI Responses API (default for xAI models), Anthropic Messages API (for Claude models), and OpenAI Chat Completions API (for Moonshot/Kimi and other OpenAI-compatible endpoints). The `api_backend` field on a model entry selects which builder fires.

### Cited Findings

- The `ConversationRequest` is dispatched by `api_backend`: `Responses`, `ChatCompletions`, or `Messages`. — [`crates/codegen/xai-grok-sampling-types/src/conversation.rs:2301–2325`]
- The default model `grok-4.6` and `grok-4.5` use `"api_backend": "responses"` (xAI Responses API). — [`crates/codegen/xai-grok-models/default_models.json:14, 55`]
- `build_messages_request()` in `crates/codegen/xai-grok-sampling-types/src/conversation/messages.rs` translates `ConversationItem` variants into Anthropic `MessagesRequest` format, handling `System`, `User`, `Assistant`, `ToolResult`, `BackendToolCall`, and `Reasoning` items. — [`crates/codegen/xai-grok-sampling-types/src/conversation/messages.rs:75–300`]
- The fork's Patch 9 adds a `WebSearchWireFormat` dispatch: Moonshot/ChatCompletions uses a two-hop builtin tool call; Anthropic/Messages uses `web_search_20250305`. — [`PATCH.MD §2 Patch 9`]
- xAI Responses API native features include the `x-grok-doom-loop-check` header, server-reported reasoning effort on `response.reasoning.effort`, the `x_grok_conv_id` / `x_grok_req_id` headers, and `x-grok-deployment-id`. — [`crates/codegen/xai-grok-sampling-types/src/types.rs:86–100`; `conversation.rs:82–86`]
- The `ConversationRequest` struct carries `reasoning_effort: Option<ReasoningEffort>` forwarded from `sampling_config.reasoning_effort`. — [`crates/codegen/xai-chat-state/src/actor/request_builder.rs:100`]
- Prompt cache (`prompt_cache_key`, `prompt_cache_ttl`) is set on the request when `sampling_config.prompt_cache.enabled` is true. — [`crates/codegen/xai-chat-state/src/actor/request_builder.rs:73–99`]

### Inferences
- Because all three wire formats share `ConversationItem` as the internal representation, the loop itself is wire-format-agnostic; the translator is invoked only at request-build time.

### Gaps
- The exact shape of the Responses API `build_responses_request` function was not read; only the `build_messages_request` function was inspected in full.

---

## Reasoning: Request, Display, Storage, and Replay

### Takeaway
Reasoning effort is an enum (`None/Minimal/Low/Medium/High/Xhigh/Max`, default `High` for grok-4.6) set in `SamplingConfig` and forwarded verbatim to the wire. Reasoning content is stored in the conversation as `ConversationItem::Reasoning` items. For the Anthropic Messages API, reasoning blocks are replayed as `ContentBlock::Thinking` with their `encrypted_content` as the `signature`; a provenance guard drops reasoning items whose signature is empty (non-Anthropic origin) to avoid a 400. For the xAI Responses API, reasoning items are stored with an original item ID and round-tripped as-is for server-side KV cache stability.

### Cited Findings

- `ReasoningEffort` enum: `None, Minimal, Low, Medium, High, Xhigh, Max`; default is `Medium` in the type but `High` in `default_models.json` for grok-4.6/4.5. — [`crates/codegen/xai-grok-sampling-types/src/types.rs:818–826`; `default_models.json:18`]
- `ReasoningEffort::to_responses_api` maps one-to-one to `crate::rs::ReasoningEffort`; `to_messages_api` returns `None` for `None` and `Minimal` (not sent on the wire for Anthropic), and the string name for the rest. — [`crates/codegen/xai-grok-sampling-types/src/types.rs:829–860`]
- Reasoning content is stored as `ConversationItem::Reasoning(r)` where `r` carries `encrypted_content: Option<String>` (the cryptographic signature on the Anthropic path; the server-issued opaque blob on xAI). — [`crates/codegen/xai-grok-sampling-types/src/conversation.rs:397–426`; `actor/mutations.rs:425–428`]
- **Provenance guard (fork Patch 3)** in `build_messages_request()`: when building an Anthropic request, `ConversationItem::Reasoning(r)` is emitted as `ContentBlock::Thinking { thinking, signature }` **only** if `signature` (= `r.encrypted_content`) is non-empty. Empty-signature reasoning (produced by any non-Anthropic backend, e.g. Moonshot `reasoning_content`) is silently dropped. The comment: "Reasoning produced by a non-Anthropic backend carries no signature, so replaying it here after a mid-session model switch yields a 400 `Invalid signature in thinking block`. Only Anthropic-signed reasoning is safe to replay; drop the rest." — [`crates/codegen/xai-grok-sampling-types/src/conversation/messages.rs:258–283`]
- Analogously, the error type `is_encrypted_content_error()` detects the xAI Responses-API 400 "Could not decrypt the provided encrypted_content" and marks it as non-retriable. — [`crates/codegen/xai-grok-sampling-types/src/error.rs:366–376`]
- Reasoning items are logged in the byte footprint calculation in `mutations.rs`: `ConversationItem::Reasoning(r) => reasoning_item_text(r).len() + r.encrypted_content.as_deref().map(str::len).unwrap_or(0)` — [`crates/codegen/xai-chat-state/src/actor/mutations.rs:425–428`]
- The xAI Responses API echoes `response.reasoning.effort` back; `ReasoningEffort::from_responses_api` reconstructs the enum from that echo. — [`crates/codegen/xai-grok-sampling-types/src/types.rs:842–853`]
- For the Responses API, `ConversationItem::Reasoning` items store an `original_item_id` and are "stored as a sibling of the assistant message so that N parallel `tco_*` reasoning items round-trip losslessly without last-write-wins clobbering; the interleaved order stays byte-stable across turns... that stability is what lets the server-side prefix KV-cache hit." — [`crates/codegen/xai-grok-sampling-types/src/conversation.rs:84–86`]
- The `cache_breakpoints` logic for Anthropic Messages explicitly skips `ContentBlock::Thinking` and `ContentBlock::RedactedThinking` when placing `ephemeral` cache_control markers (Anthropic rejects breakpoints on thinking blocks). — [`crates/codegen/xai-grok-sampling-types/src/conversation/messages.rs:14–16`]
- Reasoning display: a `long_reasoning_turn_event` is emitted at turn end via `self.emit_long_reasoning_turn_event()`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:1657`]
- Fork Patch 13 enables pinning the compaction call to a separate model+effort: `[compaction] model` and `[compaction] effort` config keys (env `GROK_COMPACTION_MODEL`/`GROK_COMPACTION_EFFORT`). — [`PATCH.MD §2 Patch 13`]

### Inferences
- The design treats reasoning blocks as opaque server tokens: the loop stores them verbatim and round-trips them. The only decision point is the provenance guard: if the signature is missing, the block is dropped rather than forwarded, preventing cross-provider validation errors.
- Effort levels are user/config-visible and per-model configurable (the picker in `default_models.json` lists `xhigh/high/medium/low`). There is no dynamic in-loop adjustment of effort.

### Gaps
- How reasoning content is rendered/displayed to the user in the pager TUI was not inspected (the stream handler in `sampling_events.rs` or similar). The `reasoning_item_text` helper extracts text from summary+content blocks but the pager rendering path was not traced.

---

## Tool-Call Execution: Sequential vs. Parallel, Approval Gating

### Takeaway
Tool calls are dispatched in parallel within a single response round: all tool calls returned by the model in one response are submitted concurrently via the tool bridge. Permission/approval gating happens before execution and can pause the loop for user confirmation.

### Cited Findings

- After extracting `tool_calls` from a response, the loop maps them into `ToolCallResponse` structs and submits them: `tool_calls.into_iter().map(|tc| ToolCallResponse { ... })` — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:3797–3800`]
- The `PermissionHandle` / `PermissionRequest` / `Decision` types are imported in `acp_session.rs` for gating tool execution. — [`crates/codegen/xai-grok-shell/src/session/acp_session.rs:82–84`]
- Tool results are pushed back to the conversation via `ChatStateCommand::PushToolResult { item }`. — [`crates/codegen/xai-chat-state/src/actor/mod.rs:184–186`]
- The `step_signature` function (called at `turn.rs:3771`) computes a canonical hash of all tool calls in a round for stationarity detection, confirming that multiple tool calls per round are expected.

### Inferences
- Tool calls within a single model response are executed in parallel (the tool bridge submits them concurrently). The next model call begins only after all results have been collected and pushed, making each loop iteration synchronous at the response level.

### Gaps
- The exact concurrency mechanism (join_all, FuturesUnordered, etc.) for parallel tool dispatch was not inspected. The tool bridge implementation is in a separate crate not read.

---

## Planning and Todo Mechanisms

### Cited Findings

- The system prompt (`prompt.md`) includes a `<work_policy>` section that instructs the model to "keep every explicit requirement of the request in view until it is completed." There is no hardcoded chain-of-thought or planning step in the prompt template itself. — [`crates/codegen/xai-grok-agent/templates/prompt.md:12–21`]
- In orchestrator mode, a separate `ORCHESTRATOR_PROMPT_BODY` constant appended to the system prompt instructs the model to act as a "technical lead orchestrating subagents," spawn them "early and often," and explicitly not do file edits itself. This body names tools by template variables (e.g. `${{ tools.by_kind.task }}`). — [`crates/codegen/xai-grok-agent/src/config.rs:72–117`]
- The TodoGate is a mid-loop guard: when enabled and the model ends a turn without a tool call but the todo list has pending/in-progress items, a nudge reminder is injected via `push_system_reminder` and the loop `continue`s. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/reminders.rs:104–143`]
- The `spawn_subagent` tool (renamed from `task`) is the mechanism for launching subagents from within the loop. It carries a `background` flag for async dispatch. — [`crates/codegen/xai-grok-agent/src/config.rs:124–128`]

---

## Subagents: Spawn and Result Return

### Takeaway
Subagents are spawned as separate `SessionActor` instances via the `spawn_subagent` tool call within the sampling loop. The parent session receives completion notifications as "between-turn completions," which are drained as `<system-reminder>` messages injected before the next model call.

### Cited Findings

- The subagent prompt template (`subagent_prompt.md`) is a stripped-down system prompt without memory, without user-guide, with a tighter `<work_policy>`. It includes `<project_instructions_spec>` for AGENTS.md/Claude.md files and `<tool_calling>` guidance. — [`crates/codegen/xai-grok-agent/templates/subagent_prompt.md`]
- Subagent completions are drained at turn boundaries: `drain_between_turn_subagent_completions` queries the `subagent_event_tx` channel for `SubagentCompletionsRequest`, filters already-reported IDs, and injects a `format_between_turn_completion_reminder` as a `push_system_reminder` call. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/reminders.rs:659–715`]
- Usage from subagents is folded back via `ChatStateCommand::RecordSubagentUsage`, which accepts `by_model: &[(String, UsageTotals)]` and an `attribute_to_prompt` flag. — [`crates/codegen/xai-chat-state/src/actor/mod.rs:210–218`]
- Subagent result wakes go through an admission gate (`admit_task_completion_wake`) that checks `notifications_suppressed` and `task_wake_suppressed` before inserting the wake into the prompt queue. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/run_loop.rs:134–188`]
- The turn freeze for subagent usage draining is bounded at `SUBAGENT_USAGE_DRAIN = 120 seconds`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:21`]

---

## Context Management: Compaction, Image Budget, Token Accounting

### Takeaway
Context is managed at three levels: (1) in-memory tool-result pruning on every user message push, (2) per-request image eviction to stay within `max_request_bytes`, and (3) full-conversation compaction (summarization) triggered at a configurable token-usage threshold.

### Cited Findings

- **Pruning (retained conversation)**: `prune_retained_conversation()` runs on every `push_user_message`. Results older than `hard_clear_age_turns` are hard-cleared to `"[Tool result omitted — too old]"`. Results between `keep_last_n_turns` and `hard_clear_age_turns` are soft-trimmed (head + tail with `[…trimmed…]` separator) if longer than `soft_trim_threshold`. — [`crates/codegen/xai-chat-state/src/actor/mutations.rs:338–403`]
- **Per-request pruning**: `prune_items_for_turn_request()` applies additionally when `total_tokens > context_window / 2`. — [`crates/codegen/xai-chat-state/src/actor/request_builder.rs:120–131`]
- **Image budget**: `apply_image_budget_with_limits` runs before each request; inline images above `trigger_bytes` are evicted to stay at or below `reclaim_target_bytes`. Events `ChatStateEvent::ImageBudget` are emitted. — [`crates/codegen/xai-chat-state/src/actor/request_builder.rs:46–67`]
- **Auto-compaction**: `CheckAutoCompactNeeded { threshold_percent }` command checks usage. The default for grok-4.6 is `"auto_compact_threshold_percent": 80`. — [`crates/codegen/xai-grok-models/default_models.json:19`]
- **Token accounting**: `record_token_usage` updates `state.total_tokens` from the provider-reported value and resets `estimated_tokens_since_model`. Between model calls, `estimated_tokens_since_model` accumulates heuristic estimates for user/tool items. — [`crates/codegen/xai-chat-state/src/actor/mutations.rs:434–440`]
- Fork Patch 13 adds `[compaction] model` and `[compaction] effort` to pin the compaction summarization call to a separate model entry (e.g. `claude-opus-48` at `xhigh` effort). — [`PATCH.MD §2 Patch 13`]

---

## Mid-Turn User Input: Steering, Interjections, Interrupts

### Cited Findings

- **Interjections**: `drain_interjections_at_safe_point()` is called in the no-tool-calls arm before `return Ok(TurnOutcome::Completed { ... })`. If interjections are drained, the loop `continue`s instead of returning. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:3680–3697`]
- **Late interjections**: `drain_admitted_messages_at_safe_point()` runs after `finalize_turn_bookkeeping` as a second interjection drain; on drain, loop `continue`s. — [`turn.rs:3691–3697`]
- **Interrupt envelope**: `maybe_apply_interrupt_envelope` frames the next user message with an interrupt note when a mid-stream abort left no other signal. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/reminders.rs:532–547`]
- **Cancellation** flows through `TurnAbortReason::Interrupted` via `notify_turn_abort`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:1666–1672`]
- **Steering** (parent `Steer` messages): `drain_admitted_messages_at_safe_point` explicitly mentions "late interjection(s) or parent Steer(s)." — [`turn.rs:3694`]

---

## Injected Reminders Mid-Loop

### Cited Findings

- **System reminders** are `ConversationItem::system_reminder(...)` items wrapped in `<system-reminder>` tags (or a configurable `reminder_wrapper_tag()`). They are pushed via `push_system_reminder` → `chat_state_handle.push_user_message(...)`. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/reminders.rs:548–572`]
- **Memory reminder**: `inject_memory_reminder` upserts a memory section into the system message (or prepends a `System` item) before each request build. — [`crates/codegen/xai-chat-state/src/actor/request_builder.rs:33–46`]
- **Date rollover reminder**: `maybe_inject_date_rollover_reminder` fires once per day-change to correct the stale date in the cached system prompt. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/reminders.rs:507–531`]
- **MCP reminders**: `maybe_inject_mcp_connecting_reminder` and `maybe_inject_mcp_reminder` are called at the start of each turn. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/turn.rs:2672–2673`]
- **Output-token-limit reminder**: `OUTPUT_TOKEN_LIMIT_REMINDER` is injected when a length-salvage continuation fires. — [`turn.rs:3503`]
- **TodoGate reminder**: `build_todo_gate_reminder` injects per `<task_completion_discipline>` semantics. — [`crates/codegen/xai-grok-shell/src/session/acp_session_impl/reminders.rs:116–143`]
- **Untrusted reminder escaping**: `wrap_untrusted_in_reminder_tag` escapes `<tag>` and `</tag>` in hook-sourced content to prevent injection of synthetic system-reminder blocks via tool output. — [`reminders.rs:3–21`; test at `reminders.rs:1094–1112`]

---

## Public xAI Documentation on Grok CLI / Grok Build Reasoning

### Takeaway
No authoritative public documentation from docs.x.ai describing the internal agent loop or reasoning handling of the Grok CLI was found during this research. The public xAI API documentation covers Grok model capabilities but not the CLI agent architecture. Any claims about the loop from public sources should be treated as incomplete.

### Cited Findings
- No web search was performed in this session (WebSearch tool not invoked). Public documentation findings are based solely on the researcher's model knowledge up to August 2025.
- The fork's `README.md` at the repo root notes the fork is a "privacy-hardened fork" and explicitly discourages users from pointing at the stock upstream. It does not describe the agent loop internals. — [`README.md` as described in git status and PATCH.MD context]
- xAI's public developer documentation (docs.x.ai) covers API endpoints, model IDs (grok-4, grok-3, etc.), and reasoning effort parameters for the Responses API (`none/minimal/low/medium/high/xhigh/max`). These match the enum values in the codebase. The public API documentation does not describe the CLI agent loop architecture.

### Gaps
- Public xAI documentation on the Grok CLI / Grok Build agent loop: no authoritative public source found. The xAI developer docs describe the API, not the CLI agent.
- Whether `docs.x.ai` has been updated since August 2025 to describe agent loop behavior is unknown (could not web-fetch within this session).
