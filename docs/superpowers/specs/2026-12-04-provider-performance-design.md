# Provider-aware model performance

## Intent

Reduce token spend and latency for non-Grok models, with Kimi as the first concrete target, while preserving provider-native reasoning and tool-call behavior. Apply the same policies to main turns, auxiliary calls, compaction, workflows, and subagents. Make rejected retries and cache writes visible so reported usage reflects real provider work.

## Evidence

- Main requests currently set `prompt_cache_key: None`; Chat Completions has no wire field for it. Only Responses side calls explicitly send a key.
- Moonshot documents `prompt_cache_key` for coding-agent session affinity, automatic prefix caching, and `prompt_cache_options.ttl` values `5m` and `1h`: https://platform.kimi.ai/docs/api/chat and https://platform.kimi.ai/docs/guide/context-caching
- Kimi K3/K3.1 defaults to `reasoning_effort = "max"` when omitted. Direct Kimi K3 requires preserved `reasoning_content`; reasoning must not be globally stripped.
- Kimi reports `prompt_tokens_details.cache_write_tokens`, which the current normalized usage parser drops.
- Empty/reasoning-only responses share a retry ceiling of 15 attempts. Their usage is discarded, so repeated full prompts and completions can be absent from session and subagent totals.
- Tool-result pruning is disabled when memory configuration is absent, and pruning eligibility uses the previous response's token total rather than a current estimate including recent tool output.
- Public `xai-org/grok-build` at `2bdd1d6a` has the same `SOURCE_REV` as this checkout and no additional Kimi optimization to port.
- Pi (`earendil-works/pi` at `2e808095`) confirms the value of endpoint/model-specific capabilities, native reasoning replay, disjoint cache-read/write accounting, and restrained retry ladders. Its sandboxed tool composition is a larger follow-up, not part of this change.
- Hermes (`NousResearch/hermes-agent` at `e271ab67`) independently validates capability-gated cache fields, durable reasoning with route-specific wire filtering, current-size pruning, and unified rejected-attempt accounting. Its measured tool deferral saves tokens but adds discovery turns and can regress clarification/small-model latency.
- Google documents `gemini-4-neon` with a 1,048,576-token context and 65,536 normal synchronous output tokens. Its OpenAI-compatible Chat Completions endpoint supports Bearer `GEMINI_API_KEY` and reasoning effort; Neon uses implicit caching. Native Gemini uses the Interactions API, while Antigravity exposes its full harness through `agy acp`.
- Antigravity `/swarm`, OpenAI Swarm, and Swarms are orchestration concepts rather than inference transports. Grok already has isolated subagents, model policies, worktrees, messaging, resume, and usage folding on which equivalent workflows can be built.

## Goals

1. Send stable cache identity and supported retention controls on main and child requests.
2. Use a lower explicit default reasoning effort for direct Kimi K3 models while preserving user overrides.
3. Normalize cache-write usage and expose cache hit/write behavior for accepted and rejected attempts.
4. Bound empty-response amplification and account for every billable attempt exactly once.
5. Prune old tool output consistently without changing active tool-call/reasoning semantics.
6. Keep provider policies inheritable by models and automatically used by subagents.
7. Add a supported Gemini 4 Neon profile through Google's OpenAI-compatible transport, with correct limits and parameter handling.

## Non-goals and anti-goals

- No native Gemini Interactions or Antigravity ACP client in this change; Neon uses Google's Chat Completions compatibility endpoint. Native Gemini and Antigravity harness integration require separate implementation designs.
- No removal of reasoning required by Kimi K3, Responses encrypted reasoning, or Anthropic signed thinking.
- No cache warming, speculative requests, automatic model fallback, dynamic tool injection, or model-written code execution.
- No unlimited retry ladder or hidden rejected-attempt usage.
- No new cache fields sent indiscriminately to unknown Chat Completions endpoints. Existing Responses key behavior remains as a compatibility exception.
- No change to fork/resume defaults, subagent concurrency, or unlimited top-level agent turns in this change.

## Approaches considered

### Provider-aware policies on the existing transports — selected

Add a small cache/reasoning policy to model/provider resolution, carry it through sampling configuration, and apply it at wire conversion. This uses the existing shared HTTP, stable-prefix, subagent-model, and usage infrastructure. It supports direct vendors and gateways without multiplying clients.

### Dedicated vendor adapters

Separate native adapters could expose every vendor feature, but would duplicate protocol conversion, retry, streaming, and telemetry. The immediate Kimi needs fit the existing transports.

### Isolated Kimi patches

Hardcoding Kimi fields in Chat Completions would be smaller, but would leave gateways, other vendors, subagents, and future retention/reasoning options without a consistent contract.

## Design

### 1. Provider and model policy

Add optional `prompt_cache_key: bool`, `prompt_cache_ttl`, and `reasoning_effort` settings to `[model_providers.<id>]`, inherited by referencing models. Existing model-level reasoning configuration wins. Add model-level cache overrides with the same names. Supported TTL strings are `5m`, `1h`, and `default`; `default` clears an inherited TTL and leaves the server default. Configuring TTL implies cache-key enablement unless the model explicitly disables the key. Propagate policy through provider merging, model metadata, both sampling-config types, initial spawn, model switching, config reconstruction, and manual subagent reconstruction.

Direct `api.moonshot.ai` and `api.moonshot.cn` endpoints receive conservative automatic defaults. Match hosts case-insensitively through parsed URLs and match K3/K3.1 model slugs case-insensitively at a name boundary; K2 and unrelated gateway/Kimi Code hosts do not match:

- `prompt_cache_key = true` for supported Kimi Chat Completions requests.
- `reasoning_effort = "low"` for K3/K3.1 when neither provider nor model configuration sets effort.
- TTL remains omitted (`5m` server default) unless configured.

Explicit provider/model settings are the mechanism for gateways and other compatible vendors. URL/model detection supplies defaults only for recognized direct Kimi routes; it never overrides user configuration. Existing Responses cache-key behavior remains enabled.

### 2. Stable identity and wire mapping

Populate the internal conversation request's cache key from its stable conversation identifier when policy enables it. Add optional `prompt_cache_key` to Chat Completions serialization. Add Kimi `prompt_cache_options: {"mode":"implicit","ttl":...}` only when TTL is explicitly configured. Keep mapping capability separate from resolved policy: backend support does not enable a field, and diagnostics record actual key presence.

Use the same resolved policy for retries, auxiliary calls, direct Chat compaction construction, and subagent sessions. Parent-aligned side calls continue using the parent identity; independent child sessions use their own stable identity. Normalize keys deterministically to at most 64 characters, using a cryptographic digest suffix when shortening so distinct source IDs remain distinct. Avoid credentials and personal data.

Kimi locks a prefix's TTL at first write. Freeze the requested TTL for the conversation/cache scope and document that changing configuration affects a new write after expiry or a new prefix, not an existing entry. Capture `Msh-Usage-Cache-Write-Tokens-5m` and `Msh-Usage-Cache-Write-Tokens-1h` response headers when present; label configured TTL as requested and provider headers as observed.

### 3. Usage and cache diagnostics

Add `cache_write_tokens` to Chat Completions prompt-token details and map it to the existing normalized `cache_creation_prompt_tokens`. Preserve the full-prompt invariant: cache reads and writes are subsets of `prompt_tokens`, with no double counting.

Emit structured per-attempt usage before response acceptance. Label accepted/rejected attempts, backend, model, retry class, cache reads, cache writes, uncached input, output, and reasoning tokens. Session and folded subagent ledgers include every provider-reported rejected response—empty, doom-loop, and length-policy rejection—exactly once. Missing provider usage remains incomplete; do not synthesize tokens. A dedicated ledger-only path avoids live context, last-turn, output-budget, signal, and `numTurns` changes. Accepted attempts retain their existing single recording path.

### 4. Empty-response retry bound

Give empty and reasoning-only responses a dedicated maximum of two total attempts using a separate empty-attempt counter that does not consume the transport/rate-limit budget. An existing configured `max_retries` of zero or one still disables the additional attempt; otherwise the empty cap applies. Preserve cancellation, authentication, overflow, and transient-error behavior, including interleaved transport and empty failures. The second attempt uses the same model and cache identity. For reasoning-only output, add a short request-only reminder to provide the visible final answer; never persist rejected reasoning or the reminder. A truly empty response may be retried unchanged. After the bound, return the existing empty-response error with complete available usage accounted.

### 5. Context and agentic workflow savings

Enable the existing age-based tool-result pruning independently of memory configuration. Trigger pruning from the existing `total_tokens + estimated_tokens_since_model` current-size estimate, retaining the existing 50% threshold, recent-turn protection, head/tail trimming, and hard-clear age. Apply equivalent request-only pruning/image transformations to parent-aligned side calls so their serialized prefix remains identical after pruning; a stable key does not repair divergent content.

Do not change Kimi reasoning replay, ordinary fresh-subagent context isolation, fork/resume behavior, model pins, or output budgets. Provider policies flow into those paths through resolved sampling configuration. Add tests proving a subagent using Kimi inherits its cache key/effort/TTL and that rejected child usage folds into the parent report.

### 6. Gemini 4 Neon compatibility profile

Add a built-in provider/model profile using `https://generativelanguage.googleapis.com/v1beta/openai`, Bearer authentication from `GEMINI_API_KEY`, model `gemini-4-neon`, a 1,048,576-token context, and 65,536 normal synchronous output tokens. Support `low`, `medium`, `high`, and `xhigh` reasoning effort without inventing a disabled-reasoning mode. Leave effort at the provider default unless the user configures it.

For Gemini 4, omit custom `temperature` and `top_p` because Google ignores them and may emit warnings. Rely on implicit prefix caching with stable tools/system/reasoning state; do not send Anthropic markers or assume a prompt-cache key activates Gemini caching. Preserve any returned thought/tool signature state needed for multi-turn replay. Label this integration Gemini OpenAI-compatible, not native Antigravity.

Document equivalent manual provider configuration for custom gateways. Test streaming text, reasoning, incremental tool calls, usage, multi-turn tool replay, model switching, and subagent inheritance. Authenticated live interoperability is a rollout check requiring explicit authorization.

### 7. Deferred Antigravity and swarm tracks

- **Native Gemini:** design an Interactions transport for native steps, thought signatures, stateful/stateless continuation, usage, and streaming if compatibility-mode fidelity is insufficient.
- **Antigravity harness:** design an official `agy acp` subprocess bridge with its own authentication, permissions, lifecycle, streaming, session, and steering behavior. Do not use undocumented inference endpoints or reuse subscription tokens as raw API credentials.
- **Antigravity-style swarm:** map coordinator/workers, public messaging, verifier workers, idle sleep/wake, model selection, and shared-or-isolated worktrees onto existing Grok subagents. Every worker's usage remains separate and folded into the parent report.
- **OpenAI Swarm/Swarms:** reuse handoff and specialist patterns where useful without adding a dependency on OpenAI's archived educational Swarm. Any Swarms-specific integration requires a separately verified API contract.

### 8. Other deferred optimizations

After measurements, consider cache-waste summaries, configurable agent token/turn budgets, budgeted-child compaction, selective stable tool deferral, direct-Kimi sibling cache-scope experiments, and Pi/Hermes-style sandboxed read-only tool composition. Keep core coding and clarification tools eager in any deferral experiment. These need separate designs because they change execution semantics, quality/latency tradeoffs, or spend tokens proactively.

## Product identity: Grokzilla

The fork's public display name is **Grokzilla** and its primary installed command is **`gz`**. Runtime help/version, installer, packages, and user documentation share that identity. Internal Rust crate names, protocol identifiers required for compatibility, upstream repository references, and mandated authorship remain stable.

Existing `~/.grok` configuration, credentials, sessions, and workspace data remain readable. A future `~/.grokzilla` preference may use explicit legacy fallback; this change performs no destructive migration and does not rename repository hosting or rewrite history.

## Decisions requiring user review after rollout

- Whether real Kimi measurements justify shared cache identity among sibling subagents; initial implementation retains independent child identity.
- Whether selective tool deferral improves total task cost after extra discovery turns; core coding and clarification tools remain eager.
- Whether native Gemini Interactions fidelity or full Antigravity `agy acp` support justifies dedicated transports.
- Whether an Antigravity-style swarm UX should add a coordinator/public board/verifier policy over existing Grok subagents.
- Whether sandboxed model-written tool composition meets the security and permission model.
- Whether Grokzilla should later migrate default storage away from `.grok`; this release preserves compatibility.

## Verification

- Wire tests: Chat/Responses/Messages cache fields, TTL omission and values, key stability/bounds, and unknown-endpoint opt-in behavior.
- Resolution tests: provider inheritance, model overrides and TTL clearing, direct Kimi defaults and non-matches, CLI/persisted/menu effort preservation, and pinned/overridden subagent inheritance.
- Usage tests: Kimi cache-write parsing, disjoint totals, rejected-to-accepted/exhausted accounting for all rejection classes, missing usage, unchanged `numTurns`/live context, and child-to-parent folding.
- Retry tests: two-attempt empty-response cap, configured retry disabling, successful second attempt, exhausted attempts, and interleaved transport/empty failures.
- Context tests: pruning without memory config, current-size triggering, recent-turn and unanswered-tool-round protection, reasoning-aware estimates, reasoning preservation, and main/side-call serialized prefix equality after pruning.
- Neon tests: profile defaults, omitted sampling parameters, reasoning options, implicit-cache telemetry, streaming/tool replay, and subagent policy inheritance.
- Retry tests include the request-only reasoning-only reminder and prove it never enters durable history.
- Run focused crate tests, relevant shell/session integration tests, formatting, and GitNexus change analysis. No live paid benchmark will run without explicit authorization; live cache-hit and quality validation remain rollout checks.
