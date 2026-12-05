# OpenAI Codex CLI — Reasoning Loop Style

Sources consulted: OpenAI engineering blog "Unrolling the Codex agent loop" (Jan 23 2026, Michael Bolin); codex-rs source code at github.com/openai/codex (accessed Dec 2026, main branch); OpenAI Responses API reasoning docs at developers.openai.com; OpenAI Sep 2025 "Introducing upgrades to Codex" launch post; OpenAI community forum threads on encrypted_content and store:false. Source dates noted per claim where known.

---

## Main turn loop location and shape

### Takeaway
The turn loop is not a single function but a layered set of types: `CodexThread` owns the session and handles input admission; `LocalAgentControl` routes messages and manages spawns; `AgentControl` (trait in `agent/api.rs`) defines the turn contract; the actual per-turn model→tool→loop runs inside the session worker, with the protocol shape documented in `codex-rs/docs/protocol_v1.md`.

### Cited Findings
- **Protocol document:** `codex-rs/docs/protocol_v1.md` defines the canonical loop shape. A *task* is Codex's work in response to user input. A session runs at most one task at a time. A task is a series of *turns*. — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **Turn definition:** A turn is one iteration of a task: send a prompt (or the previous turn's output) to the model, stream the SSE response until completion, execute tools, apply patches, emit messages, and pause for approval when needed. A turn's output becomes the next turn's input (turns chain). — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **CodexThread (codex-rs/core/src/codex_thread.rs):** Owns the session (`Arc<Session>`), session I/O channel handle, turn admission state, and reasoning config snapshots (`reasoning_effort`, `reasoning_summary`). Input submission uses `TurnInputMode`: `StartOrSteer`, `StartIfIdle`, `Steer { expected_turn_id }`, `ContinueIfIdle { expected_previous_turn_id }`, or `RecoverTurnRequest`. — [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs)
- **Turn admission state:** Three states: `Idle`, `Pending { turn_id }`, `Admitted { turn_id }`. A slot can be reserved before Core assigns a turn ID. `ensure_execution_capacity_for_turn_start` is checked before every non-steer turn start. — [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs)
- **LocalAgentControl (codex-rs/core/src/agent/control.rs):** Routes user input to `thread.start_or_steer_resolved_turn(...)`. Outcomes: `Started { turn_id }`, `Steered` (input added to active turn), `NotSubmitted { reason }`. Inter-agent messages use `Op::InterAgentCommunication`. — [codex-rs/core/src/agent/control.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/control.rs)
- **AgentControl trait (codex-rs/core/src/agent/api.rs):** `admit_turn` returns a guard tracking execution until it drops. `turn_finished` reports completion and delivers results by worker version. `record_usage` accounts for each inference response. — [codex-rs/core/src/agent/api.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/api.rs)
- **Submissions queue (SQ) and event queue (EQ):** The UI submits ops over SQ; Codex emits events over EQ. Submissions carry a `sub_id`. Events carry a non-unique ID matching the `sub_id` of the user-turn op that started the task. Transport is any bidirectional channel; events serialize as newline-delimited JSON for non-framed transports. — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **Blog description:** Each user message starts a "turn" (called a "thread" in Codex). Within a turn, the agent alternates between model inference and tool calls until the model returns an assistant message with no tool call, ending the turn. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **ModelClient session structure:** `ModelClient` is session-scoped. `ModelClientSession` is created per turn and holds the WebSocket cache and `x-codex-turn-state` sticky-routing token. Each request loop re-resolves client setup and aborts with `TurnAborted` if the auth owner changed. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)

### Inferences
- The actual per-turn model-call→tool-dispatch loop likely lives in a session worker that calls `ModelClient::stream_responses_*`, processes SSE items, dispatches tool calls, and feeds tool outputs back into the next inference step, all within one "turn" slice. This loop body was not directly visible in the files fetched.
- The `agent/` directory has submodules `control`, `host`, `turn_metrics`, `role`, `registry`, `history`, `status`, suggesting the loop body is in `host.rs` (not successfully fetched).

### Gaps
- The file `codex-rs/core/src/agent/host.rs` returned 404, so the innermost model-call→tool-dispatch loop body is not directly confirmed from source.
- It is not confirmed whether the loop dispatch is a single Tokio task with a `select!` or multiple cooperating tasks.

---

## What ends a turn

### Takeaway
A turn ends on five conditions: no further tool calls from the model, new user input (aborts current), `Op::Interrupt`, a fatal error, or the task blocking on approval. Turn metrics track `Completed`, `Failed`, `Interrupted`, or `Suspended` outcomes.

### Cited Findings
- **Five termination conditions (from protocol_v1.md):** (1) the model finishes and a turn produces no output to feed into another turn; (2) new user-turn input arrives, aborting the current task and starting a new one; (3) the UI sends `Op::Interrupt`; (4) a fatal error occurs (e.g. exceeding Model connection retry limit); (5) the task is blocked waiting for user approval of a command or patch. — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **Turn metric outcomes:** A `TurnComplete` event ends a turn as Completed (or Failed if it carries an error). A `TurnAborted` event ends a turn as Interrupted (with reason and optional error info). Suspension ends a turn as Suspended. Each attempt records at most one end. — [codex-rs/core/src/agent/turn_metrics.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/turn_metrics.rs)
- **Response streaming termination:** Turn end is signaled by SSE events `response.output_text.done` and `response.completed`. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **Suspension vs. shutdown:** `suspend_turn_and_shutdown` (root threads only) stops the active root turn without recording `TurnAborted` or `TurnComplete`, so another worker can recover it under the same turn ID. Descendant turns are interrupted but not recovered. — [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs)
- **Budget-based termination:** `SessionBudgetExceeded` returned from `record_usage` signals exhaustion of a shared budget; `rollout_budget` module tracks this. — [codex-rs/core/src/agent/api.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/api.rs)

### Inferences
- Condition (2) — "new user input aborts current task" — corresponds to the `Steer` input mode when the turn is already active, and to `TurnInputMode::StartOrSteer` when it preempts.

### Gaps
- No explicit turn-count limit was found (a numeric maximum number of turns per task). The protocol spec does not define one.

---

## Wire API: Responses API, stateless design, reasoning replay

### Takeaway
Codex is fully stateless: it does not use `previous_response_id`. Every request resends the full history. `store: false` is a fixed request field. Reasoning encrypted items are always requested via `include: ["reasoning.encrypted_content"]` and replayed in every subsequent input array. WebSocket transport (v2) is preferred for lower latency; HTTP SSE is the fallback.

### Cited Findings
- **`store: false` is a fixed value:** The client sets `store: false`, `stream: true`, `tool_choice: "auto"` as fixed request fields. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **No `previous_response_id`:** Codex does not use `previous_response_id`. Requests are fully stateless. This supports Zero Data Retention (ZDR). The cost of this is quadratic growth of data sent per turn. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **ZDR and encrypted content:** ZDR customers can still use prior reasoning because the `encrypted_content` field is decrypted on the server. Encrypted items are replayed across tool calls and turns by including them in later `input` arrays. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **`include: ["reasoning.encrypted_content"]` always set:** The client always requests `reasoning.encrypted_content`. It also requests `output.encrypted_content` when output token replay is enabled for OpenAI. For non-OpenAI providers, encrypted content is stripped from all items except Reasoning, Compaction, and ContextCompaction. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **Incremental (continuation) requests:** A request is sent incrementally only if all non-input fields match the previous request and the input extends the previous baseline (including server output items). Reset reasons reported as labels include `model_changed`, `tools_changed`, `reasoning_changed`, `text_changed`, `input_shortened`, `input_mismatch`. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **WebSocket transport:** Connections are opened lazily and cached per turn. Handshake sends `OpenAI-Beta: responses_websockets=2026-02-06`. Best-effort prewarm sends `generate: false`. HTTP 426 or failures trigger `force_http_fallback` for the whole session. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **API endpoints:** ChatGPT login uses `chatgpt.com/backend-api/codex/responses`; API-key auth uses `api.openai.com/v1/responses`; `--oss` mode defaults to local Ollama/LM Studio endpoint. Azure is also supported. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **Prompt caching:** `prompt_cache_key` follows a session-derived or custom policy. Changes to `tools`, `model`, sandbox, approval mode, or working directory cause cache misses. Mid-conversation changes are handled by appending new developer/user messages (not editing earlier ones) to preserve prefix exactness. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop); [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **Responses API: `reasoning.context` for multi-turn replay:** `all_turns` renders compatible reasoning from earlier turns into the next sample. GPT-5.6 models default to `all_turns`. GPT-6.1 Sol supports it. Earlier models default to `current_turn`. Works with stateless full-history replay. — [developers.openai.com/api/docs/guides/reasoning](https://developers.openai.com/api/docs/guides/reasoning)
- **Stateless `store: false` usage pattern:** Set `store: false`, keep every output item from each response in original order, append the next user message, and send the complete history on each request. Changing earlier items (the prefix) can cause API to drop reasoning on GPT-6.2 and later; appending new items does not. `input_transformations` field shows if reasoning items were removed and why. — [developers.openai.com/api/docs/guides/reasoning](https://developers.openai.com/api/docs/guides/reasoning)
- **Community-confirmed failure mode:** Stateless multi-turn tool-calling sessions on Azure failed after 3–4 round-trips with invalid encrypted content error on a model from April 2026. — [community.openai.com](https://community.openai.com/t/how-to-use-reasoning-encrypted-content-with-store-false-stateless/1286934)

### Inferences
- The incremental/continuation path in `client.rs` is an optimization that avoids resending unchanged prefix items when the full-history resend would be identical to the previous baseline — effectively a client-side "delta" send that reuses the existing server WebSocket connection state.
- Codex sets `reasoning.context = AllTurns` for Responses Lite mode (see below), which may correspond to multi-turn reasoning replay for certain model/plan combinations.

### Gaps
- The exact field name for `reasoning.context` in codex-rs client code was not confirmed from source; only the general Responses API docs confirm the field semantics.
- Whether Codex sets `reasoning.context` on standard (non-Responses-Lite) calls was not confirmed from source.

---

## Reasoning controls: effort, summary, model family

### Takeaway
Reasoning effort is resolved per-request via `resolve_reasoning_effort()` using the requested effort or model default. Summaries are included only if the provider and model support them. For Responses Lite, `reasoning.context` is set to `AllTurns`. The model (GPT-5-Codex family) adapts thinking time dynamically based on task complexity.

### Cited Findings
- **Effort resolution:** Client uses the requested effort or the model default, resolved through `resolve_reasoning_effort`. Verbosity applied only when the model supports it; otherwise a warning is logged and it is dropped. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **Summary inclusion:** `reasoning.summary` is included only if the provider supports reasoning summaries, the model supports the parameter, and the setting is not `None`. Stream options use `SequentialCutoff` summary delivery only for OpenAI providers with concurrent summaries enabled and a summary present. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **Responses Lite context:** `reasoning.context` is set to `AllTurns` for Responses Lite. Otherwise omitted so the server default applies. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **Responses API effort levels:** Supported values: `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`. Each model supports a subset. GPT-6 Astra/GPT-6.2 Astra/GPT-6.2 Sol return HTTP 400 for `none`. GPT-6.1 Sol doesn't support `none` or `minimal` and defaults to `medium`. — [developers.openai.com/api/docs/guides/reasoning](https://developers.openai.com/api/docs/guides/reasoning)
- **Reasoning summaries API:** Set `reasoning.summary` to get a summary. `auto` gives the most detailed summary the model supports (equivalent to `detailed` for most reasoning models). Summaries appear in the `summary` array of the `reasoning` output item. Some models may require organization verification. — [developers.openai.com/api/docs/guides/reasoning](https://developers.openai.com/api/docs/guides/reasoning)
- **Mid-conversation effort change:** To change effort mid-conversation, add a `configuration_update` item to the input instead of changing the request-level setting. — [developers.openai.com/api/docs/guides/reasoning](https://developers.openai.com/api/docs/guides/reasoning)
- **GPT-5-Codex adaptive reasoning:** GPT-5-Codex adjusts how long it thinks based on task complexity — faster on small requests, longer on large refactors. On the hardest 10% of requests, it roughly doubles its reasoning and iteration time. In testing, it worked independently for more than 7 hours on a large task. — [OpenAI, Sep 15 2025](https://openai.com/index/introducing-upgrades-to-codex/)
- **Reasoning summaries absent in a 2026 Codex release:** Community post reports that reasoning summaries stopped rendering in a recent Codex CLI release, with requests using `store: false` and `reasoning.encrypted_content`. — [community.openai.com](https://community.openai.com/t/codex-i-miss-the-reasoning-summaries/1386528)
- **`last_sampling_cot_removed`:** `CodexThread` tracks `last_sampling_cot_removed`, which reports whether the latest completed sampling request removed chain-of-thought. — [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs)

### Inferences
- `last_sampling_cot_removed` suggests Codex actively tracks whether the model's chain-of-thought was dropped from a request (e.g. due to a provider reset or model change), which could affect reasoning continuity.
- The `reasoning_changed` reset reason for incremental requests confirms reasoning effort/summary settings are part of the cache key; changing them mid-session triggers a full re-send.

### Gaps
- The exact mapping of `model_reasoning_effort` config field to the Responses API `reasoning.effort` values (the specific string mapping) was not confirmed from source code.
- Whether Codex CLI exposes a user-facing `--reasoning-effort` flag is not confirmed; only the internal config fields `reasoning_effort` and `reasoning_summary` were observed.
- Specific reasoning behavior for GPT-5.1-codex-max vs GPT-5.2-codex models was not found in primary sources.

---

## Tool-call execution: shell, apply_patch, update_plan, parallel calls

### Takeaway
Codex exposes shell, apply_patch, update_plan, web search, and MCP tools. Parallel tool calls are enabled when the prompt allows it and Responses Lite is off. Shell calls go through sandboxing and exec-policy; MCP tools are not sandboxed by Codex.

### Cited Findings
- **Built-in tools:** Shell tool (Codex's own), `apply_patch` (for file edits), `update_plan` (built-in planning tool), Responses API web search, and MCP tools from user config. Tool calls appear as `function_call` items; results return as `function_call_output` items linked by `call_id`. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **Parallel tool calls:** Enabled only when the prompt allows it and Responses Lite is off. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **Sandbox and approval:** Subdirectories in `codex-rs/core/src/`: `exec_policy/`, `sandboxing/`, `guardian/`, `unified_exec/`. Shell escalation commits carry sandbox config in escalation requests so cached approval can't silently rerun a command with different permissions. — [codex-rs/core/src/ (GitHub directory listing)](https://github.com/openai/codex/tree/main/codex-rs/core/src); [commit notes from mirrors, early 2026]
- **Approval modes:** Protocol supports `ExecApprovalRequest` events (approval requests) and `Op::ExecApproval` ops (approve or deny). `--full-auto` was removed in v0.149.0 (August 2026) and `untrusted` approval policy retired. — [codex.danielvaughan.com blog, Aug 31 2026](https://codex.danielvaughan.com/2026/08/31/codex-cli-sandbox-permission-hardening-full-auto-removed-untrusted-retired-fail-closed/); [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md) (note: blog is secondary source, not official)
- **MCP tools:** Not sandboxed by Codex; must enforce their own guardrails. Sent as `AdditionalTools` under Responses Lite, or as raw JSON for the Responses API. MCP tool exposure, approval templates, and skill dependencies are distinct modules: `mcp.rs`, `mcp_tool_approval_templates.rs`, `mcp_skill_dependencies.rs`, `mcp_tool_exposure.rs`. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop); [codex-rs/core/src/ listing](https://github.com/openai/codex/tree/main/codex-rs/core/src)
- **Tool invocation lookup:** Tool invocations are looked up by `turn_id` and `call_id`. Injected tool outputs require each retained call and its output to be adjacent, with the call first and the same retention policy. — [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs)

### Inferences
- The `guardian_review.rs` module likely implements the "review mode" where a secondary model reviews actions before they execute — consistent with the `approvals_reviewer` optional field in `Op::UserTurn`.

### Gaps
- The exact schema of the `update_plan` tool call (fields, plan format) was not confirmed from primary source code.
- Whether `apply_patch` and `update_plan` are defined as Responses API function tools or as custom tool implementations in `function_tool.rs` was not confirmed.

---

## Planning: update_plan tool, plan mode, AGENTS.md

### Takeaway
Planning uses a built-in `update_plan` tool. System prompts instruct the model to skip the plan tool for simple tasks (~25%) and always make multi-step plans. AGENTS.md files provide per-directory user instructions aggregated into the prompt (up to 32 KiB). A TL;DR checkpoint alignment step was added in January 2026.

### Cited Findings
- **update_plan tool:** Built in, not from MCP. The model is instructed to skip it for straightforward tasks (roughly the easiest 25%) and never make single-step plans. After completing a sub-task on a plan, the model should update the plan. — [codex-rs/core/gpt_5_codex_prompt.md](https://github.com/openai/codex/blob/main/codex-rs/core/gpt_5_codex_prompt.md); [codex-rs/core/gpt-5.1-codex-max_prompt.md](https://github.com/openai/codex/blob/main/codex-rs/core/gpt-5.1-codex-max_prompt.md); [codex-rs/core/gpt-5.2-codex_prompt.md](https://github.com/openai/codex/blob/main/codex-rs/core/gpt-5.2-codex_prompt.md)
- **PlanDelta event:** Protocol emits `PlanDelta` for streaming proposed plan text when a `<proposed_plan>` block appears in plan mode. `TurnStarted` includes `collaboration_mode_kind`. — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **TL;DR checkpoint:** A January 2026 commit adds a TL;DR checkpoint step, so Codex aligns on direction before drafting a full plan ("aligns on direction before Codex drafts a long, decision-complete plan"). — [commit notes from git mirrors, Jan 2026]
- **AGENTS.md:** User instructions aggregated from `AGENTS.md` files, with a 32 KiB default limit. Inserted as a developer message in the prompt payload. `agents_md.rs` and `agents_md_manager.rs` modules handle loading. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop); [codex-rs/core/src/ listing](https://github.com/openai/codex/tree/main/codex-rs/core/src)
- **Prompt structure (Responses API payload):** Three main parts: `instructions` (from config or per-model base instructions), `tools`, and `input`. Input items in order: (1) developer message describing sandbox (shell tool only), (2) optional developer message from `config.toml`, (3) optional developer message from AGENTS.md files, (4) environment context message (cwd + shell). — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)

### Inferences
- The base instructions per model (gpt_5_codex_prompt.md, gpt-5.1-codex-max_prompt.md, gpt-5.2-codex_prompt.md) contain no step-by-step reasoning instructions; reasoning is entirely implicit/model-internal. The prompts focus on communication style, safety stops, and plan tool usage policy.

### Gaps
- The exact list of `collaboration_mode_kind` values and what they change about the loop behavior was not found in primary sources.
- Whether "plan mode" is a distinct mode that changes the tool set or just enables `PlanDelta` streaming was not confirmed.

---

## Context management and auto-compaction

### Takeaway
When the input exceeds `auto_compact_limit`, Codex calls a `/responses/compact` endpoint that returns a `type=compaction` item with opaque `encrypted_content`. Earlier manual `/compact` command produced a plain-text summary. Prompt caching makes growth "linear rather than quadratic" for cache-hitting turns.

### Cited Findings
- **Auto-compaction trigger:** When a token threshold (`auto_compact_limit`) is crossed, the `input` is replaced with a smaller representative list by calling `/responses/compact`. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **Compaction item:** The `/responses/compact` endpoint returns a `type=compaction` item with opaque `encrypted_content`. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **Compaction modules:** codex-rs/core/src contains approximately 10 `compact*.rs` files covering: conversation compaction, remote compaction, v2 compaction, media compaction, token-budget compaction, and tool-output compaction variants. — [codex-rs/core/src/ listing](https://github.com/openai/codex/tree/main/codex-rs/core/src)
- **Prompt caching effect:** Cache hits make cost "linear rather than quadratic." The new prompt is an exact prefix of the old one. Changes to tools, model, sandbox, approval mode, or working directory cause cache misses; mid-conversation changes are handled by appending not editing. — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)
- **Compaction item handling:** Non-OpenAI providers: encrypted content is stripped from all items except Reasoning, Compaction, and ContextCompaction. — [codex-rs/core/src/client.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/client.rs)
- **Quadratic growth:** Each turn lengthens the prompt used to sample the model; full history is resent every request (no `previous_response_id`). — [OpenAI Engineering Blog, Jan 23 2026](https://openai.com/index/unrolling-the-codex-agent-loop)

### Gaps
- The `/responses/compact` endpoint is described in the blog but its exact request/response schema was not confirmed from the codex-rs source (compact_remote.rs returned 404 on raw GitHub fetch).
- Whether `token_budget` compaction variant is a client-side trim or a separate server call was not confirmed.

---

## Subagents and multi-agent features

### Takeaway
Codex supports multi-agent trees: child agent threads can be spawned with a depth limit, with MAv1/MAv2 protocol variants. `codex exec` runs non-interactively. Inter-agent communication is an `Op::InterAgentCommunication` submission.

### Cited Findings
- **Child agent spawning:** `spawn` starts a child and accepts initial input. `create_child` and `prepare_child` available on `CodexThread`. Spawning has a depth limit enforced by `exceeds_thread_spawn_depth_limit` / `next_thread_spawn_depth`. — [codex-rs/core/src/agent/api.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/api.rs); [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs)
- **MAv1/MAv2 protocol variants:** Completion watchers behave differently for MAv2 vs MAv1: MAv2 sends a `CompletionWatcher` message to the parent's path with `trigger_turn: false`; MAv1 injects a `SubagentNotification` fragment. Namespaces depend on version: `Disabled`, `MultiAgentV1`, or the configured tool namespace or `Functions`. — [codex-rs/core/src/agent/control.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/control.rs)
- **Mailbox queue:** `take_mailbox` returns queued non-turn-starting mail in order. `watch_mailbox` is a `tokio::sync::watch` receiver for unread mail. — [codex-rs/core/src/agent/api.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/api.rs)
- **Non-interactive mode (`codex exec`):** Referenced in the prompt files and release notes as a non-interactive execution path. — inferred from project structure and release notes listing.
- **Inter-agent communication:** `Op::InterAgentCommunication { communication, start_options }` with `communication.trigger_turn` boolean controlling whether the message starts a turn. — [codex-rs/core/src/agent/control.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/control.rs)

### Gaps
- The full schema and flow of `codex exec` (non-interactive mode) was not confirmed from primary source.
- Whether subagents have their own independent reasoning effort settings or inherit from parent was not confirmed from source (the API trait says "V2 spawn snapshots resolve effort against startup metadata without changing the child's configured effort" — suggesting inheritance with possible override at spawn).

---

## Mid-turn user input: steering, interrupts

### Takeaway
Mid-turn user input can steer (add to) an active turn or interrupt it. The `Steer` input mode carries an `expected_turn_id` to prevent race conditions. `Op::Interrupt` aborts the active task. The `RequestUserInput` tool call allows the model to ask a question during a turn.

### Cited Findings
- **Steer mode:** `TurnInputMode::Steer { expected_turn_id }` adds input to an active turn. Result `Steered` is returned. A fresh UUIDv7 is returned as the submission ID. Declined input is neither recorded nor queued. — [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs); [codex-rs/core/src/agent/control.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/agent/control.rs)
- **Op::Interrupt:** Protocol operation that interrupts a running turn. — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **RequestUserInput event:** `RequestUserInput` event asks the user for input during a tool call; questions can include options and an `isOther` flag for free-form answers. Answered with `Op::UserInputAnswer`. — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **New user turn aborts current task:** New user-turn input arriving aborts the current task and starts a new one (loop termination condition 2). — [codex-rs/docs/protocol_v1.md](https://github.com/openai/codex/blob/main/codex-rs/docs/protocol_v1.md)
- **Elicitation counter:** Out-of-band elicitations (user-input requests that occur outside the normal approval flow) are tracked by a counter behind a `Mutex` in `CodexThread`. First increment registers with session; last decrement clears registration. — [codex-rs/core/src/codex_thread.rs](https://github.com/openai/codex/blob/main/codex-rs/core/src/codex_thread.rs)

### Gaps
- How steering input is inserted into the ongoing model context (e.g. as a new user message item or as a system injection) was not confirmed from source.

---

## System prompt: how the model is instructed to think

### Takeaway
System prompts for all three GPT-5-Codex model variants examined (gpt_5_codex_prompt.md, gpt-5.1-codex-max_prompt.md, gpt-5.2-codex_prompt.md) contain no explicit instructions for step-by-step reasoning, chain-of-thought preamble, or thinking aloud. Reasoning is entirely implicit/model-internal. Prompts focus on communication style, safety halts, and plan-tool usage policy.

### Cited Findings
- **No explicit reasoning instructions:** All three prompt files give no instructions about hidden reasoning, chain-of-thought, or how to think through problems. No separate thinking phase or reasoning format is defined. — [codex-rs/core/gpt_5_codex_prompt.md](https://github.com/openai/codex/blob/main/codex-rs/core/gpt_5_codex_prompt.md); [codex-rs/core/gpt-5.1-codex-max_prompt.md](https://github.com/openai/codex/blob/main/codex-rs/core/gpt-5.1-codex-max_prompt.md); [codex-rs/core/gpt-5.2-codex_prompt.md](https://github.com/openai/codex/blob/main/codex-rs/core/gpt-5.2-codex_prompt.md)
- **Plan tool policy (all prompts):** Skip plan tool for straightforward tasks (~25%); never make single-step plans; update plan after completing each sub-task. — [all three prompt files above]
- **Safety halt instruction:** "If this happens, STOP IMMEDIATELY and ask the user how they would like to proceed" (triggered on unexpected mid-task changes). — [all three prompt files above]
- **GPT-5-Codex prompting guide principle:** "Less is more" — over-prompting can reduce quality. — [OpenAI prompting guide, Sep 23 2025](https://cookbook.openai.com/examples/gpt-5-codex_prompting_guide) (redirected; not directly read)
- **Model-level adaptive reasoning:** The model itself decides how long to reason based on task complexity. This is not controlled by the system prompt. — [OpenAI, Sep 15 2025](https://openai.com/index/introducing-upgrades-to-codex/)
- **Five prompt files in codex-rs/core:** `gpt-5.1-codex-max_prompt.md`, `gpt-5.2-codex_prompt.md`, `gpt_5_1_prompt.md`, `gpt_5_2_prompt.md`, `gpt_5_codex_prompt.md` — per-model base instructions. — [codex-rs/core/ listing](https://github.com/openai/codex/tree/main/codex-rs/core)

### Gaps
- The contents of `gpt_5_1_prompt.md` and `gpt_5_2_prompt.md` (non-Codex GPT-5 variant prompts) were not fetched.
- Whether any of the model prompts were updated for 2026 model variants (GPT-6.x family) is unknown.
