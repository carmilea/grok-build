# Google Antigravity and Gemini CLI — Reasoning Loop Styles

> Research date: December 2026. Sources dated where known. Antigravity is closed-source; claims from extracted/reverse-engineered system prompts are explicitly labelled **[UNOFFICIAL — extracted prompt]**.

---

## Antigravity: Agent Task Model (Planning vs Fast mode, task_boundary, Artifacts, plan→execute→verify)

### Takeaway
Antigravity's loop is explicitly three-phase: PLANNING (research + plan for approval), EXECUTION (tool calls against the approved plan), and VERIFICATION (evidence capture + walkthrough). A `task_boundary` tool externalises loop state as named Markdown Artifacts; "Fast mode" skips the PLANNING phase for simple/isolated work.

### Cited Findings

- **Official 5-step loop:** The agent (1) inspects context (reads files, checks workspace rules), (2) plans the next step (chooses file edits or diagnostic commands), (3) calls a tool (file edit, terminal run, MCP query, browser open), (4) reads the result (compiler output, test assertions, screenshots), (5) iterates or finishes (repeats until verification passes, then summarises the diff for review). — [antigravity.google/docs/learn/how-agents-work/](https://antigravity.google/docs/learn/how-agents-work/) (accessed Dec 2026)

- **Three phases labelled (plan → execute → verify):** Google's launch blog states agents "autonomously plan, execute, and verify complex tasks across the editor, terminal, and browser." Artifacts (task lists, implementation plans, screenshots, browser recordings, walkthroughs) are the tangible deliverables of each phase. — [developers.googleblog.com — Build with Google Antigravity](https://developers.googleblog.com/build-with-google-antigravity-our-new-agentic-development-platform/) (Nov 2025)

- **`task_boundary` tool [UNOFFICIAL — extracted prompt]:** For complex tasks the agent calls `task_boundary` to (a) set a task name and summary, (b) track the current mode as PLANNING, EXECUTION, or VERIFICATION, and (c) post progress updates without flooding the user. Simple work (quick refactors, single-file edits, question-answering) skips the tool entirely. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts) (reverse-engineered; repo disclaimer: "may be incomplete or partially accurate")

- **Planning mode [UNOFFICIAL — extracted prompt]:** The agent researches requirements, writes `implementation_plan.md`, and waits for approval. If the user requests changes the agent stays in PLANNING, updates the same file, and re-requests review until approved. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Fast mode [UNOFFICIAL — extracted prompt]:** A shorter (~300-line) system prompt that retains the identity, workspace info, tools, and web guidelines but omits `task_boundary` and persistent context. Designed for isolated/minor changes where the structured planning step adds latency without value. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Fast vs Planning cost/speed (third party):** Planning mode uses a Gemini 3 Pro-class model, takes 10–30 s, and costs ~5–10× a Fast call. Fast mode uses a Gemini 2.5 Flash-class model and takes ~1–3 s. — [antigravitylab.net — Multi-Agent Production Patterns](https://antigravitylab.net/en/articles/agents/antigravity-agentkit-2-0-multi-agent-production-patterns) (2026; third-party, unverified)

- **Artifact types [UNOFFICIAL — extracted prompt]:**
  - `task.md` — checklist with three states (uncompleted / in-progress / completed), each item tagged with an ID comment
  - `implementation_plan.md` — goal description, user review requirements, proposed changes by component, verification plan, confidence assessment
  - `walkthrough.md` — post-implementation summary with changes made, verification results, embedded screenshots or recordings
  — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **User feedback on Artifacts folded back into loop:** Reviewers can comment on an Artifact "like a doc, and the agent incorporates the feedback without stopping its execution." — [developers.googleblog.com — Build with Google Antigravity](https://developers.googleblog.com/build-with-google-antigravity-our-new-agentic-development-platform/)

- **Confidence assessment [UNOFFICIAL — extracted prompt]:** Before notifying users, the agent rates its confidence 0.0–1.0 against six factors: gaps in addressing the request, unverified assumptions, complex logic with unknowns, non-trivial interaction risks, ambiguous requirements, and irreversible changes. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Orchestrator pattern (official, paid tiers):** Pairs a Planning-mode planner model with a Fast-mode executor model inside one conversation. Available on Pro, Ultra, and Enterprise. — [antigravity.google/docs/learn/how-agents-work/](https://antigravity.google/docs/learn/how-agents-work/)

### Inferences
- The three Artifact files (`task.md`, `implementation_plan.md`, `walkthrough.md`) are the loop's externalised reasoning trace — they serve both as the agent's structured plan and as the human's review surface. The loop only advances between phases after each file is reviewed/approved.
- Fast mode essentially collapses PLANNING into a single implicit step inside the first model call, with no Artifact written.

### Gaps
- Official Google documentation for `task_boundary` has not been found. The only source is the reverse-engineered prompt repo, whose disclaimer says the extraction may be incomplete.
- The exact trigger for switching between PLANNING and EXECUTION phases (approval signal format, API call or UI event) is not documented publicly.
- Official docs for the `/plan` page on antigravity.google returned 404 at time of research.

---

## Antigravity: Agent Manager / "Mission Control", Subagents, Browser Subagent

### Takeaway
Agent Manager is the official name for Antigravity's multi-agent orchestration surface. It lets a user spawn and monitor multiple asynchronous agents across workspaces; a built-in `browser` subagent handles computer-use tasks and returns results to the parent via message passing. Nesting is capped at 10 levels.

### Cited Findings

- **Agent Manager as mission control:** Google describes it as "mission control for spawning, orchestrating, and observing multiple agents across multiple workspaces in parallel." — [developers.googleblog.com — Build with Google Antigravity](https://developers.googleblog.com/build-with-google-antigravity-our-new-agentic-development-platform/) (Nov 2025)

- **Asynchronous, multi-workspace model:** The Manager is where you "create, run, and monitor agents across multiple workspaces, especially when you want work happening in parallel." — [antigravity.google/blog/google-io-2026-feature-deep-dive](https://antigravity.google/blog/google-io-2026-feature-deep-dive) (Google I/O 2026 deep-dive, May 2026)

- **Subagent API — `invoke_subagent` tool:** Parent calls `invoke_subagent` with a role and initial prompt. Workspace options: `inherit` (parent's workspace), `branch` (isolated Git worktree), `share` (shared directory). Subagents do not inherit parent conversation history. A parent can run several concurrently. Nesting is capped at 10 levels. — [antigravity.google/docs/subagents](https://antigravity.google/docs/subagents) (official docs, accessed Dec 2026)

- **Built-in subagent types:** `research` (codebase exploration), `browser` (web pages), `self` (clone of calling agent). — [antigravity.google/docs/subagents](https://antigravity.google/docs/subagents)

- **How subagent results return:** A finished subagent sends a result message to its parent and goes idle. Idle subagents can be re-woken. Agents can message parents, subagents, or peers by conversation ID and can read each other's transcripts. — [antigravity.google/docs/subagents](https://antigravity.google/docs/subagents)

- **Browser subagent launch path:**
  - Personal Google Accounts in Antigravity App v2.30.0+: main agent launches single or parallel browser subagents automatically in the built-in browser; `/browser` command also works.
  - Antigravity CLI and business/enterprise accounts: invoke via `/browser` to connect to Google Chrome.
  — [antigravity.google/docs/subagents](https://antigravity.google/docs/subagents)

- **Browser subagent capabilities:** UI playtesting, visual screenshots, console/network inspection. Can interact with tabs not in focus. — [antigravity.google/docs/subagents](https://antigravity.google/docs/subagents); [wikidocs.net (Korean)](https://wikidocs.net/312573) (third-party)

- **I/O 2026 expansion:** "Subagents are now modular, specialized, or blank-slate assistant agents spawned programmatically by the main agent" and "can also be run as asynchronous background tasks." — [antigravity.google/blog/google-io-2026-feature-deep-dive](https://antigravity.google/blog/google-io-2026-feature-deep-dive) (May 2026)

- **Computer-use model identification:** Official docs do not name a specific "computer-use model" for the browser subagent. Wikipedia notes the model selector includes Gemini Flash variants alongside Pro models. — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity) (Wikipedia, accessed Dec 2026)

- **Product evolution (Wikipedia):** At I/O 2026 (May 19, 2026) the original Antigravity app was relaunched as Antigravity 2.0 with a new CLI and Python SDK. The original VS Code-based editor became "Antigravity IDE." A third-party source says the legacy IDE's Agent Manager is being removed in a future release, but this is unconfirmed by official changelog. — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity); [mcp.directory — Antigravity 2.0](https://mcp.directory/blog/antigravity-2-launch-google-io-2026) (third-party)

### Inferences
- The parent-agent-reads-subagent-transcript pattern (via conversation ID) is structurally similar to a gather step in a fork-join pattern: the parent's loop pauses, launches subagents, and resumes after reading their transcripts rather than receiving a structured function return.
- The lack of a named computer-use model suggests Antigravity uses a standard Gemini Flash model with screenshot-based tool definitions rather than a dedicated multimodal agent model.

### Gaps
- Official docs do not describe the data format of the subagent result message or how it is merged into the parent's context window.
- No official confirmation of which Gemini model variant powers the `browser` subagent specifically.

---

## Antigravity: Review/Approval Policies as Loop Gates

### Takeaway
Antigravity exposes three named execution stances (Turbo / default / Strict/Sandbox) that gate how much autonomy the agent has inside its loop. Per-subagent overrides allow fine-grained control. Hooks provide `PreToolUse`/`PostToolUse` intercept points.

### Cited Findings

- **Turbo mode:** Agents run terminal commands without asking for approval. — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity)

- **Strict mode (formerly Secure Mode):** Actions need approval and commands run in a sandbox with restricted network access. Secure Mode was added December 8, 2025; renamed Strict Mode February 2026. — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity)

- **sandboxing timeline:** Terminal command sandboxing added for macOS (January 2026) and Linux (March 2026). — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity)

- **Per-subagent execution policy:** `commandExecutionPolicy` values: `off`, `auto`, `eager`, `sandbox`. Default is `sandbox`. Permission requests surface in the main UI or the subagent panel; Alt+J jumps to next subagent awaiting approval, Ctrl+K approves inline. — [antigravity.google/docs/subagents](https://antigravity.google/docs/subagents)

- **Hooks as loop gates:** `PreToolUse` and `PostToolUse` lifecycle hooks in `.agents/hooks.json` or `~/.gemini/config/hooks.json` can run shell scripts, e.g. blocking risky commands or auto-formatting files. — [antigravity.google/docs/learn/how-agents-work/](https://antigravity.google/docs/learn/how-agents-work/)

- **Review at plan boundary:** The launch blog describes human review of the plan before execution proceeds and of diffs before accepting edits. An image asset named `settings-review-policy-manual` (no accompanying text) was observed in the page source. — [developers.googleblog.com — Build with Google Antigravity](https://developers.googleblog.com/build-with-google-antigravity-our-new-agentic-development-platform/)

- **Planner-Executor pattern approval:** Third-party docs recommend human approval of the Planner's subtask dependency graph at first, loosening as confidence grows; a dashboard setting auto-terminates requests above a cost threshold. — [antigravitylab.net — Multi-Agent Production Patterns](https://antigravitylab.net/en/articles/agents/antigravity-agentkit-2-0-multi-agent-production-patterns) (third-party)

### Inferences
- The existence of a UI element named `settings-review-policy-manual` strongly implies a named "review policy" setting with at least a "manual" option (and likely "auto" / "agent-decides" options), consistent with what third-party guides call "review policy."
- The `commandExecutionPolicy` per-subagent enum is structurally an approval gate injected at each tool-call step in the subagent's loop.

### Gaps
- Official documentation for a named `review_policy` or `agent_decides` setting has not been found (the docs page at `/docs/learn/permissions/` returned 404). The third-party framing ("agent-decides") may be community terminology, not an official setting name.
- Exact semantics of `auto` vs `eager` in `commandExecutionPolicy` are undocumented in sources found.

---

## Antigravity: Knowledge Items, Memory, Rules, Workflows, Skills

### Takeaway
Antigravity's persistent memory is a two-tier system: raw conversation logs and distilled "Knowledge Items" (KIs) produced by a dedicated knowledge subagent. Rules, Workflows, and Plugin bundles provide declarative loop configuration that loads at session start.

### Cited Findings

- **Knowledge Items (KIs) [UNOFFICIAL — extracted prompt]:** Checked before any research step. Treated as starting points to verify, not as ground truth. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Persistent context storage [UNOFFICIAL — extracted prompt]:** Raw conversation logs in `.system_generated/logs`; distilled KIs produced by a knowledge subagent and stored separately. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Official knowledge base:** The launch blog says agents can "save useful context and code snippets to a knowledge base to improve future tasks." — [developers.googleblog.com — Build with Google Antigravity](https://developers.googleblog.com/build-with-google-antigravity-our-new-agentic-development-platform/)

- **Workspace rules [UNOFFICIAL — extracted prompt]:** Loaded from workspace configuration before the agent loop starts. The ~600-line planning-mode prompt references workspace paths, OS details, access restrictions, and custom workflows from `.agent/workflows/*.md`. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **MCP config:** Global config in `~/.gemini/config/mcp_config.json`; per-project in `.agents/mcp_config.json`. — [antigravity.google/docs/learn/how-agents-work/](https://antigravity.google/docs/learn/how-agents-work/)

- **Plugin bundles:** Bundles of skills, MCP servers, rules, agents, and hooks available from the Marketplace, loaded at session start. — [antigravity.google/docs/learn/how-agents-work/](https://antigravity.google/docs/learn/how-agents-work/)

### Inferences
- KIs function as an external long-term memory store (akin to Claude Code's CLAUDE.md or cursor rules) but are auto-generated rather than hand-written, and are explicitly marked as requiring verification — indicating the agent is prompted not to treat them as authoritative.

### Gaps
- The format of KI storage, the trigger for the knowledge subagent to run, and the read mechanism at session start are not documented in publicly available sources.

---

## Antigravity: Models and Reasoning/Thinking Handling

### Takeaway
Antigravity runs Gemini 3 Pro as its primary model and supports Claude and GPT-OSS as alternates. Thinking levels (Gemini 3+) and thought summaries are surfaced in the UI; thought signatures must be preserved across tool-call turns. Availability of thinking-capable models is plan-gated.

### Cited Findings

- **Models at launch (Nov 2025):** Gemini 3 Pro (with generous rate limits), Anthropic Claude Sonnet 4.5, OpenAI GPT-OSS. — [developers.googleblog.com — Build with Google Antigravity](https://developers.googleblog.com/build-with-google-antigravity-our-new-agentic-development-platform/); [hackernoon.com — Gemini 3 arrives](https://hackernoon.com/gemini-3-arrives-as-google-pushes-beyond-autocomplete) (Nov 2025)

- **Model roster as of 2026 (Wikipedia):** Selector includes Gemini models (including Flash variants), Claude Opus and Sonnet, OpenAI GPT-OSS-120B. Claude 5.5 models limited to paid Google AI Pro/Ultra subscribers. Claude 4.6 models scheduled for removal November 2, 2026. — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity)

- **Fast mode uses Flash-class model (third party):** Fast mode runs a Gemini 2.5 Flash-class model; Planning mode runs a Gemini 3 Pro-class model. — [antigravitylab.net — Multi-Agent Production Patterns](https://antigravitylab.net/en/articles/agents/antigravity-agentkit-2-0-multi-agent-production-patterns) (third-party, unverified against official docs)

- **Gemini thinking levels (`thinkingLevel`):** The Gemini API uses `thinkingLevel` for Gemini 3 and 4 models. Values: `low`, `medium`, `high` (most models), `xhigh` (Gemini 4 Neon and Hydrogen only), `minimal` (some Gemini 3 models). Cannot be turned off on Gemini 4 models. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true) (official Google AI for Developers, accessed Dec 2026)

- **`thinkingBudget` deprecated on Gemini 4:** Sending `thinkingBudget` and `thinkingLevel` together returns a 400 error. For Gemini 2.5, `thinkingBudget: 0` disables thinking; `thinkingBudget: -1` enables dynamic thinking. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true)

- **`includeThoughts` for summaries:** Set to `true` to receive thought summaries. Summaries are marked with a `thought` flag. Without streaming: one final summary with the answer. With streaming: rolling incremental summaries during generation. Thought tokens bill separately and count toward `max_output_tokens`. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true)

- **`thoughtSignature` and tool-call loops:** An encrypted representation of the model's internal reasoning carried across turns (the API is stateless). Gemini 2.5 returns signatures with function-call parts; Gemini 3 and 4 may return them on any part type. SDKs handle them automatically. If managing history manually: return entire response with all parts; do not concatenate signed parts; do not merge a signed part with an unsigned one. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true)

- **Dropping `thought_signature` causes loop failure (third party):** A third-party Gemini client reported HTTP 400 errors on Gemini 2.5+ when the signature was dropped from function-call parts, breaking the tool loop. Spring AI docs confirm: when `includeThoughts` is on, signatures must be returned within the same turn of the tool-call loop. — [github.com/huggingface/AnyLanguageModel/issues/203](https://github.com/huggingface/AnyLanguageModel/issues/203); [docs.spring.io/spring-ai — Google GenAI Chat](https://docs.spring.io/spring-ai/reference/api/chat/google-genai-chat.html)

- **Disabling thinking on Gemini 3 (third party):** Gemini 3 models reject `thinkingBudget: 0`; correct approach is `thinkingLevel: "low"`. Hermes Agent PR author notes this was a Gemini 3+ breaking change. — [github.com/NousResearch/hermes-agent/pull/137989](https://github.com/NousResearch/hermes-agent/pull/137989) (third-party PR, unverified)

### Inferences
- Antigravity almost certainly preserves `thoughtSignature` values across all tool-call turns internally (since it uses the Google SDK for Gemini calls, and the SDK handles this automatically per official docs).
- Thought summaries surfaced in Antigravity's UI are the `includeThoughts`-generated summaries, not the raw thinking tokens — the raw thinking is not transmitted to clients.

### Gaps
- No official Antigravity documentation has been found that describes how thought summaries are shown in the UI (whether always-on, behind a toggle, or hidden by default).
- Official docs do not confirm whether Claude or GPT-OSS models are run with any equivalent "thinking" or chain-of-thought configuration when selected in Antigravity.

---

## Antigravity: Extracted System Prompts — Planning, task_boundary, Tool Discipline

### Takeaway
The only public source for internal prompt details is a reverse-engineered GitHub repo whose maintainer warns the extraction "may be incomplete or partially accurate." Key revelations: a ~600-line planning prompt, a ~300-line fast prompt, the `task_boundary` tool definition, and the confidence-assessment framework.

### Cited Findings

- **Source:** `github.com/tfriedel/antigravity_prompts` — a reverse-engineering effort whose README explicitly disclaims completeness and accuracy. **Treat all findings from this source as UNOFFICIAL.**

- **Planning prompt identity line [UNOFFICIAL]:** Opens with: *"You are Antigravity, a powerful agentic AI coding assistant designed by the Google Deepmind team."* — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Tool categories [UNOFFICIAL]:** search, files, terminal, browser, analysis, media. 25+ tools total defined in the planning prompt. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Communication style [UNOFFICIAL]:** GitHub Markdown formatting enforced; "proactiveness guidelines" defined. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Custom workflows [UNOFFICIAL]:** Loaded from `.agent/workflows/*.md` at session start. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

- **Fast prompt omissions [UNOFFICIAL]:** Omits `task_boundary`, persistent context, and the PLANNING/VERIFICATION mode machinery. — [github.com/tfriedel/antigravity_prompts](https://github.com/tfriedel/antigravity_prompts)

### Inferences
- The ~300-line fast prompt is structurally a stripped version of the ~600-line planning prompt, suggesting the two modes share the same underlying identity and tools but differ in whether the loop has bounded phases with Artifact checkpoints.

### Gaps
- No date on the extracted prompts; they may reflect a version from 2025 that has since changed.
- Tool definitions themselves (parameters, descriptions) are not fully reproduced in the README and were not independently verified.

---

## Antigravity: 2026 Developments (CLI, SDK, Mode Changes)

### Takeaway
May 2026 (Google I/O) brought a major product split: Antigravity 2.0 (desktop app + CLI + SDK), and the original IDE relaunched separately. The CLI and SDK enabled headless and programmatic agent use cases.

### Cited Findings

- **May 19, 2026 — Antigravity 2.0 at Google I/O:** Introduced the Go-based CLI, a Python SDK for custom agents, the new desktop app, and editor extensions. The original VS Code-based editor relaunched as "Antigravity IDE." — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity)

- **Gemini CLI discontinuation (June 18, 2026):** Gemini CLI for personal Google Accounts (free, Pro, Ultra) was discontinued; users directed to Antigravity CLI. Enterprise Code Assist licenses and API-key authentication remained exempt. — [lilting.ch — Gemini self-loathing loop bug article](https://lilting.ch/en/articles/gemini-self-loathing-loop-bug) (secondary source; check official Gemini CLI docs)

- **AgentKit 2.0 (I/O 2026):** Subagents expanded beyond the single browser subagent; now "modular, specialized, or blank-slate assistant agents spawned programmatically." Subagents can run as asynchronous background tasks. — [antigravity.google/blog/google-io-2026-feature-deep-dive](https://antigravity.google/blog/google-io-2026-feature-deep-dive) (official, May 2026)

- **IDE vs app release cadence:** As of October 2026, the IDE's most recent release was August 2026 while the desktop app and CLI received frequent updates. IDE not supported for enterprise. — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity) (note: Wikipedia's internal version-number entries conflict; treat with caution)

- **Sandboxing (Jan–Mar 2026):** Terminal command sandboxing added for macOS (January 2026) and Linux (March 2026). — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity)

- **Security incident (Apr 2026):** Pillar Security disclosed a sandbox-escape flaw; patched February 28, 2026. — [en.wikipedia.org/wiki/Google_Antigravity](https://en.wikipedia.org/wiki/Google_Antigravity)

### Inferences
- The convergence of Gemini CLI into Antigravity CLI (June 2026) makes the distinction between "Gemini CLI" and "Antigravity CLI" moot for personal account users post-cutover; the two codebases may have merged or Antigravity CLI inherited Gemini CLI's loop architecture.

### Gaps
- The relationship between the Antigravity CLI codebase and the Gemini CLI open-source repo (github.com/google-gemini/gemini-cli) post-June 2026 cutover is unclear. No official statement found on whether Antigravity CLI is a fork, rebranding, or separate codebase.

---

---

## Gemini CLI: Loop Structure (packages/core, GeminiClient, Turn, CoreToolScheduler)

### Takeaway
The agent loop lives in `packages/core`. A `Turn` object streams events from one Gemini API call; the `CoreToolScheduler` concurrently executes all tool calls from that turn, then submits combined results back to open the next turn. A `LoopDetectionService` and a `MAX_TURNS` cap guard against infinite loops. The "next speaker" check handles empty-response edge cases.

### Cited Findings

- **Core as loop home:** `packages/core` owns the agent loop, all tool definitions, prompt construction, model routing, policy enforcement, and API orchestration. `packages/cli` handles terminal UI and passes user input to core. — [zread.ai — Gemini CLI Architecture Overview](https://zread.ai/google-gemini/gemini-cli/6-architecture-overview); [huggingface.co — architecture.md mirror](https://huggingface.co/datasets/LevelUp2x/adaptai/blob/main/projects/gemini-cli/docs/architecture.md)

- **GeminiClient in `packages/core/src/core/client.ts`:** Acts as the agentic loop orchestrator. One secondary source lists `MAX_TURNS = 100` in this file. — [aipositive.substack.com — From Prompt to Code Part 1](https://aipositive.substack.com/p/from-prompt-to-code-part-1-inside) (secondary); [gist.github.com/oikon48 (Japanese)](https://gist.github.com/oikon48/4165b064290b33af70c9ae9d27a9ce4b) (secondary, treat as lead)

- **Turn (`packages/core/src/core/turn.ts`):** Its `run` method is an async generator that reads the Gemini API stream and yields a typed event for each piece of information received. Actual API calls are made in `geminiChat.ts`. — [aipositive.substack.com — From Prompt to Code Part 1](https://aipositive.substack.com/p/from-prompt-to-code-part-1-inside)

- **`useGeminiStream` hook (`packages/cli/src/ui/hooks/useGeminiStream.ts`):** Consumes Turn events on the UI side; reacts based on event type; collects tool-call requests as they arrive. — [aipositive.substack.com — From Prompt to Code Part 1](https://aipositive.substack.com/p/from-prompt-to-code-part-1-inside)

- **CoreToolScheduler (`packages/core/src/core/coreToolScheduler.ts`):** Receives collected tool-call requests once the model finishes its response. Handles validation, user confirmation, execution, and result return. Starts all requested tools concurrently (without waiting for each), waits for all to complete, and combines results into one response that is submitted back to the model in the next turn. — [aipositive.substack.com — From Prompt to Code Part 1](https://aipositive.substack.com/p/from-prompt-to-code-part-1-inside)

- **Alternative scheduler location:** One source places the scheduler at `packages/core/src/scheduler/scheduler.ts` rather than `coreToolScheduler.ts`. File location may have changed between versions. — [readoss.com — Gemini CLI architecture map](https://readoss.com/en/google-gemini/gemini-cli/gemini-cli-architecture-map-of-the-monorepo) (secondary)

- **Loop detection service (`loopDetectionService.ts`):** A `LoopDetectionService` runs a check on each pass of the main loop. Detection strategies: (1) turn limit (`MAX_TURNS`, e.g. 10 in one illustrative example, 100 in another source); (2) action pattern detection — `LoopDetector` keeps last 10 actions, reports loop when most recent 2 match the 2 before them; (3) error tracking — `ErrorTracker` reports when last 3 errors are identical. — [juejin.cn — Gemini CLI source analysis (Chinese)](https://juejin.cn/post/7532319688292106278) (secondary); [learn-agent-from-gemini-cli.pages.dev — loop detection](https://learn-agent-from-gemini-cli.pages.dev/agent-loop/loop-detection) (placeholder/translation; treat as illustrative)

- **"Next speaker" check:** When the model returns an empty response, an extra LLM call decides whether it is the user's turn or the model's turn next. Added in Gemini CLI 0.4.0 (released ~September 1, 2025) as the "Model talking to itself fix." A dialog was added in 0.6.0 (~September 15, 2025) allowing users to disable detection on the spot. The PR test verifies: "should stop infinite loop after MAX_TURNS when nextSpeaker always returns model." — [lilting.ch — Gemini self-loathing loop bug (EN)](https://lilting.ch/en/articles/gemini-self-loathing-loop-bug); [github.com/google-gemini/gemini-cli/pull/28565](https://github.com/google-gemini/gemini-cli/pull/28565) (secondary; PR number, treat as lead)

- **What ends a turn:** No single official source enumerates all conditions. From secondaries: (a) tool calls exhausted (scheduler returns, loop continues), (b) no tool calls and non-empty model response (turn ends, presented to user), (c) `complete_task` called by LocalAgentExecutor sub-agent, (d) timeout, (e) `MAX_TURNS` hit. — [deepwiki.com — Agent Skills and Sub-agents](https://deepwiki.com/google-gemini/gemini-cli/3.11-agent-skills-and-sub-agents) (secondary, 429 at fetch time; found via search snippet)

- **LocalAgentExecutor and subagents:** Runs the agent in a loop until a termination condition. Creates its own registries to avoid cross-agent interference. — [deepwiki.com — Agent Skills and Sub-agents](https://deepwiki.com/google-gemini/gemini-cli/3.11-agent-skills-and-sub-agents) (from search snippet; full page returned 429)

- **Edit reliability mechanism:** The edit tool's `calculateEdit` → `ensureCorrectEdit` calls an LLM to find the correct insertion point when the model's `old_string` doesn't exactly match the file. — [aipositive.substack.com — From Prompt to Code Part 1](https://aipositive.substack.com/p/from-prompt-to-code-part-1-inside)

### Inferences
- The concurrent tool-call execution (all tools in a turn run in parallel, then combined) is a meaningful architectural choice: it reduces latency for multi-tool turns but means tools in a single turn cannot depend on each other's results.
- `MAX_TURNS = 100` from secondary sources is consistent with what would be needed for a long-running coding session while still bounding runaway loops.

### Gaps
- The exact file path for the loop detection service (`loopDetectionService.ts`) was not confirmed against the live repo. The Chinese source is secondary.
- The PR number for the "next speaker" fix (pull/28565) needs verification against the official repo — it was found as a URL pattern, not from a confirmed search result.
- What action is taken when `LoopDetector.isLooping()` returns `true` (abort, alert, ask user) is not described in found sources.

---

## Gemini CLI: Thinking Config (thinkingBudget, thinkingLevel, includeThoughts, thoughtSignature)

### Takeaway
Gemini CLI uses `thinkingLevel` for Gemini 3 and 4 models and `thinkingBudget` for Gemini 2.5. `includeThoughts` surfaces summaries in the terminal UI. `thoughtSignature` must be echoed back on every tool-call turn or the API returns a 400 error. The Gemini CLI 0.6.0 era added streaming thought summaries to the display.

### Cited Findings

- **`thinkingLevel` for Gemini 3/4:** Required for Gemini 4. Values: `low`, `medium`, `high` (most models), `xhigh` (Gemini 4 Neon/Hydrogen only), `minimal` (some Gemini 3). Cannot be turned off on Gemini 4. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true) (official, accessed Dec 2026)

- **`thinkingBudget` for Gemini 2.5:** `0` = disable thinking, `-1` = dynamic thinking. Deprecated on Gemini 4; sending with `thinkingLevel` → 400 error. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true)

- **`includeThoughts`:** Returns thought summaries marked with a `thought` flag on response parts. Without streaming: one final summary. With streaming: rolling incremental summaries. Thought tokens count toward `max_output_tokens`, creating potential truncation. `thoughtsTokenCount` in usage is billed separately. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true)

- **`thoughtSignature` carry-forward:** Encrypted representation of reasoning state; enables thought continuity across stateless API turns. Signatures appear in function-call or text parts on Gemini 2.5+; on Gemini 3/4 may appear on any part type and are required for function-calling turns. Must be returned unchanged; signed parts must not be concatenated or merged. SDKs handle automatically. — [aistudio.google.com/docs/thinking](https://aistudio.google.com/docs/thinking?generate-content=true)

- **Dropping signature breaks tool loop (third party):** A third-party Gemini client reported `HTTP 400 Bad Request` on Gemini 2.5+ when `thought_signature` was discarded from function-call parts; the tool-call loop never completed. — [github.com/huggingface/AnyLanguageModel/issues/203](https://github.com/huggingface/AnyLanguageModel/issues/203)

- **`thinkingBudget: 0` rejection on Gemini 3 (third party):** Gemini 3 models reject `thinkingBudget: 0`; correct approach for disabling/minimising thinking is `thinkingLevel: "low"` (or `"minimal"` on supported models). The Hermes Agent PR notes this as a breaking change they hit upgrading from Gemini 2.5. — [github.com/NousResearch/hermes-agent/pull/137989](https://github.com/NousResearch/hermes-agent/pull/137989)

- **`includeThoughts: false` does not turn off thinking (third party):** Setting it to `false` suppresses the summary output but does not change the model's internal reasoning or thinking budget. — [github.com/NousResearch/hermes-agent/pull/137989](https://github.com/NousResearch/hermes-agent/pull/137989)

- **Gemini CLI's thought display (OmniRoute issue, third party):** An issue in a third-party router (OmniRoute) targeting Gemini CLI's stream format described adding streaming thought summaries by default for Gemini 3/4 models via `includeThoughts`. The PR title: "feat(providers): stream Gemini 4 / 3.8 thinking-level thought summaries by default." — [github.com/cheaper-inference/OmniRoute/issues/19302](https://github.com/cheaper-inference/OmniRoute/issues/19302) (third-party; about OmniRoute, not Gemini CLI itself)

### Inferences
- Gemini CLI almost certainly keeps `thoughtSignature` in the history it submits on each turn, since it uses the Google Gen AI SDK which handles this automatically. Dropping signatures is only a risk for harnesses that manually manage history.
- Thought summaries visible in the Gemini CLI terminal are the `includeThoughts` summaries, not raw thinking tokens. The harness does not expose raw thinking to the user.

### Gaps
- No confirmed source for how Gemini CLI configures `thinkingLevel` or `thinkingBudget` by default for each model family — specifically whether the default is set in `packages/core/src/core/client.ts` or in a config file. The repo was not directly read.
- No confirmed source on how Gemini CLI displays or hides thought summaries in the terminal UI beyond the existence of the feature.

---

## Gemini CLI: Planning Features (write_todos, plan mode, subagents, compression, GEMINI.md)

### Takeaway
Gemini CLI has explicit `WriteTodos`/`EnterPlanMode`/`ExitPlanMode` tools for structured planning. `GEMINI.md` is the per-project memory/rules injection point. Chat compression handles long-session context. Subagents use `LocalAgentExecutor` with isolated registries.

### Cited Findings

- **`WriteTodos` (built-in tool):** Manages a todo list for complex workflows. — [zread.ai — Gemini CLI Architecture Overview](https://zread.ai/google-gemini/gemini-cli/6-architecture-overview)

- **`EnterPlanMode` / `ExitPlanMode` (built-in tools):** Switch the session to read-only planning mode. When in plan mode, the agent can reason and propose but cannot execute file writes or terminal commands. — [zread.ai — Gemini CLI Architecture Overview](https://zread.ai/google-gemini/gemini-cli/6-architecture-overview)

- **`GEMINI.md` as memory:** The project-level `GEMINI.md` file is injected into the system prompt at session start, analogous to Anthropic's CLAUDE.md. — [github.com/google-gemini/gemini-cli discussions](https://github.com/google-gemini/gemini-cli/discussions/12832) (GitHub discussions, 2025)

- **SDK and programmatic API (`packages/sdk`):** The `@google/gemini-cli-sdk` npm package exposes a streaming `AsyncIterable` interface for embedding the loop in Node.js apps. — [deepwiki.com — SDK and Programmatic API](https://deepwiki.com/google-gemini/gemini-cli/5.9-sdk-and-programmatic-api) (secondary); [zread.ai](https://zread.ai/google-gemini/gemini-cli/6-architecture-overview)

- **Package count evolution:** Earlier docs list 6 packages; later sources list 7 or more (adding `sdk`, `a2a-server`, `devtools`, `test-utils`). The expansion likely corresponds to the 2026 period. — [readoss.com — Gemini CLI architecture map](https://readoss.com/en/google-gemini/gemini-cli/gemini-cli-architecture-map-of-the-monorepo) (secondary)

- **Tool confirmation policy:** `Shell` and `WriteFile` require user confirmation before execution unless granted persistent approval. Read-only operations may not require confirmation. — [huggingface.co — architecture.md mirror](https://huggingface.co/datasets/LevelUp2x/adaptai/blob/main/projects/gemini-cli/docs/architecture.md)

- **Observability:** OpenTelemetry for tracing, metrics, and logs. — [zread.ai — Gemini CLI Architecture Overview](https://zread.ai/google-gemini/gemini-cli/6-architecture-overview)

- **Gemini CLI discontinuation for personal accounts (June 18, 2026):** Personal account users (free, Pro, Ultra) directed to Antigravity CLI. Enterprise Code Assist licenses and API-key auth exempt. — [lilting.ch — Gemini self-loathing loop bug](https://lilting.ch/en/articles/gemini-self-loathing-loop-bug) (secondary source)

- **ReAct framing (GitHub discussions):** A GitHub discussion proposes exposing an experimental agent framework; mentions ReAct-style framing in Gemini CLI's reasoning loop docs. — [github.com/google-gemini/gemini-cli/discussions/12832](https://github.com/google-gemini/gemini-cli/discussions/12832) (GitHub, 2025)

### Inferences
- `EnterPlanMode`/`ExitPlanMode` as explicit tools (not modes set at session start) means plan mode is toggled mid-loop by the model itself, giving the loop the ability to self-impose a read-only constraint when it determines planning is needed. This is different from Antigravity's session-level mode selection.

### Gaps
- Chat compression mechanism is mentioned in search snippets but no source describing its implementation was successfully retrieved (DeepWiki returned 429).
- Whether `GEMINI.md` supports structured memory formats (like YAML frontmatter) beyond plain Markdown is not confirmed.
- The `a2a-server` package (Agent-to-Agent) discovered in later package listings was not investigated; it may be relevant to Gemini CLI's subagent coordination mechanism.
