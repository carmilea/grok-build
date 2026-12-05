# Coding Agent Reasoning Loop Styles: Other Harnesses and Taxonomy

## OpenCode (sst/opencode, now anomalyco/opencode)

### Takeaway
OpenCode runs a session-prompt loop driven by the Vercel AI SDK with an explicit doom-loop detector in `processor.ts`, anchored-incremental compaction in `compaction.ts`, built-in `plan` and `build` agents, and reasoning traces stored as a first-class message-part type separate from text and tool calls.

### Cited Findings
- The runtime is a client/server split: a background server holds session state and executes tools; UIs are thin clients that connect to it. The main loop is in `packages/opencode/src/session/processor.ts`. — [anomalyco/opencode GitHub](https://github.com/anomalyco/opencode)
- The loop is a `while (true)` over model steps. Each iteration picks a system prompt keyed to the model family, calls the model via the Vercel AI SDK, executes all requested tools, and re-enters. The loop breaks when the final assistant message carries a finish reason other than `tool_calls` and no tool calls are pending — i.e., the model stops itself with a text response. No explicit `attempt_completion` tool. — [0bserver07 field guide – opencode](https://0bserver07.github.io/chimera/field-guide/opencode/)
- Two built-in agents: **build** (default, full filesystem/bash/tool access) and **plan** (read-only: denies file edits by default, asks permission for bash). A third, **general**, is an internal subagent used for complex searches and multistep tasks, invocable as `@general`. — [anomalyco/opencode GitHub](https://github.com/anomalyco/opencode)
- Reasoning traces are stored as their own message-part type, separate from `text` and tool-call parts. The dev.to compaction analysis says that when building the summary request for compaction, assistant reasoning blocks are converted to labeled plain text `[Assistant reasoning]` — they are not silently dropped but are down-sampled into the summary. — [OpenCode v2 Compaction Internals (dev.to, Antonio Zhu, 2026)](https://dev.to/antonio_zhu_e726fd856cd86/opencode-v2-compaction-internals-2a5d)
- **Compaction strategy (anchored incremental):** Before each turn the runner estimates the request size against the model context limit minus a 20,000-token buffer. If the request would exceed it, `ContinueAfterCompaction` is thrown, a checkpoint is written, and a summary request (capped at 4,096 output tokens, using the same model, no tools) is dispatched. This is classified as "anchored incremental summaries" in the broader harness taxonomy. — [OpenCode v2 Compaction Internals (dev.to, 2026)](https://dev.to/antonio_zhu_e726fd856cd86/opencode-v2-compaction-internals-2a5d); [arXiv:2609.00006 (Harness Engineering, 2026)](https://arxiv.org/abs/2609.00006)
- **Doom-loop detection:** The detector lives in `processor.ts` and flags a repeated tool-call pattern in the current assistant message. A reported bug (closed PR #25255) found the check inspected only the current message rather than recent history, so a repeated call spread across messages was not flagged, and the filter order was inverted. — [anomalyco/opencode PR #25255](https://gh.hhj520.top/anomalyco/opencode/pull/25255/)
- A reported failure mode: an agent stuck in a compaction/continuation loop never reaching coding work, observed on OpenCode 1.2.27. The recovery path runs "at most once" (a single ContinueAfterCompaction per turn), which is the stated mechanism to prevent loops. — [OpenCode v2 Compaction Internals (dev.to, 2026)](https://dev.to/antonio_zhu_e726fd856cd86/opencode-v2-compaction-internals-2a5d)
- Session prompt delivery has two modes: **steer** (injected immediately, highest priority) and **queue** (appended after pending work). The `POST /api/session/{sessionID}/prompt` call returns on queue, not on completion; callers poll a wait endpoint or subscribe to `session.execution.*` events. — [context7.com/anomalyco/opencode/llms.txt](https://context7.com/anomalyco/opencode/llms.txt)

### Inferences
- The first-class reasoning-part type suggests OpenCode was designed from the start for extended-thinking models (Claude 3.7+, o-series) and treats reasoning as durable, renderable content rather than transient scaffolding.
- The two-mode prompt delivery (steer vs. queue) is a lightweight human-in-the-loop mechanism that lets a user redirect a running agent without killing the session.

### Gaps
- Exact Vercel AI SDK version and which provider-specific reasoning APIs are called (e.g., whether thinking signatures are round-tripped) — not found in public sources.
- Full contents of AGENTS.md are not publicly documented in search results.
- Whether the doom-loop fix in PR #25255 shipped in a tagged release — not confirmed.

---

## Aider

### Takeaway
Aider uses a non-tool-calling, edit-format-driven loop where the model responds in plain text, edits are parsed with regexes, and a capped reflection loop (3 rounds max) feeds lint/test errors back as user messages; the architect/editor two-model split sends the architect's output as the editor's first user message with a fresh, map-disabled context.

### Cited Findings
- **No tool calling:** Aider sets `functions = None` on every model request. The model replies in plain text, and Aider parses edits from that text with regular expressions. This applies to all edit formats: SEARCH/REPLACE (default), unified diff, whole-file, and editor-diff. — [How Aider Works Under the Hood (dev.to, Masih Moafi)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)
- **Main loop:** `main()` creates a `Coder` and calls `coder.run()` in a `while True` loop. Mode or format changes raise `SwitchCoder`; `main` builds a new `Coder` carrying forward files, history, and cost. When the edit format changes, the old history is summarized first (to avoid confusing the new model). — [How Aider Works Under the Hood (dev.to)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)
- **Repo map:** Aider uses tree-sitter to extract definitions and references, caches by mtime, builds a file graph weighted by identifier matches, and runs personalized PageRank seeded by chat files and mentioned names. It binary-searches for the largest map fitting the token budget (one-eighth of the input window, clamped 1,024–4,096 tokens). — [How Aider Works Under the Hood (dev.to)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)
- **Reflection loop:** `max_reflections = 3`. After a turn, four problem types trigger a reflection: edits that don't parse or match, named files not in the chat, lint errors, and test errors. Each problem becomes the next user message, and all four types share the same three-reflection budget. — [How Aider Works Under the Hood (dev.to)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)
- **Architect/editor split:** Introduced in September 2024 blog post "Separating code reasoning and editing." The architect model plans; on confirmation ("Edit the files?") aider builds a new `Coder` on the editor model with empty history, `map_tokens = 0`, and the architect's full reply as the user message. The editor runs without the repo map. — [aider.chat/docs/usage/modes](https://aider.chat/docs/usage/modes.html); [aider.chat blog](https://aider.chat/blog)
- **Reasoning model handling:** December 2024 post "QwQ is a code architect, not an editor" argued that reasoning models excel at the architect role but should hand off to a conventional model for edits. The split is designed for this use case. — [The Architect/Editor Split (timetobuildbob.github.io)](https://timetobuildbob.github.io/blog/architect-editor-split-strong-models-for-plans/)
- **Loop terminator:** The reflection cap of 3 is the main programmatic stop. No explicit completion tool. The loop exits when the model's response produces no reflection-triggering condition and the user does not add more input. — [How Aider Works Under the Hood (dev.to)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)
- Benchmarked architect pairings include o1-preview + claude-3.5-sonnet at 82.7% SWE-bench pass rate and o1-preview + GPT-4o at 80.5%. — [deepwiki.com/Aider-AI/aider/5.5-architect-mode](https://deepwiki.com/Aider-AI/aider/5.5-architect-mode) *(third-party wiki, not official Aider benchmark post)*
- Context strategy (harness taxonomy): recursive summarization. The arXiv harness paper lists Aider under this category. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)

### Inferences
- Aider's deliberate avoidance of tool calling (using edit-format prose instead) makes it model-agnostic: it works with any model capable of following a text format, including those without function-calling APIs.
- The 3-reflection cap is a minimal doom-loop guard rather than a semantic completion check.

### Gaps
- Exact behavior of the lint/test runner integration (which commands are run, how errors are formatted into the reflection message) — not fully documented in found sources.
- Whether the architect's planning steps are injected back into the editor's context window or just the architect's final reply — the found source says "the architect's full reply" but doesn't clarify whether intermediate thoughts are included.

---

## Cline / Roo Code

### Takeaway
Cline pioneered an XML-schema tool protocol with one-tool-call per model response and mandatory human approval at each step; `attempt_completion` is the explicit loop terminator. Roo Code forked Cline and later migrated to native provider-side function calling. Plan/Act mode splitting runs distinct context-locked sessions for planning vs. execution.

### Cited Findings
- **Origin:** Cline emerged from a June 2024 Build with Claude hackathon, shortly after Claude 3.5 Sonnet's release. — [latent.space reading](https://latent.space/reading/cline-open-source-coding-agent/)
- **XML tool protocol:** Cline defines its tools in the system prompt using an XML schema and relies on the model to emit a single tool call per message in XML tags. The design philosophy is that XML is more consistent across models than provider function-calling, since models are trained on large XML corpora. — [Roo Code blog – XML tags may be more reliable (April 2025)](https://roo-code-website-3lbno5tr4-roo-code.vercel.app/blog/xml-tags-may-be-more-reliable-than-native-function-calling); [lorenzhw substack analysis](https://lorenzhw.substack.com/p/how-a-real-ai-agent-works-under-the)
- **One-tool-per-message rule:** Each model response is expected to contain at most one tool invocation. Cline waits for the result before making the next model call. — [How a Real AI Agent Works Under the Hood (lorenzhw substack)](https://lorenzhw.substack.com/p/how-a-real-ai-agent-works-under-the); [fast.io Cline internals](https://fast.io/resources/cline-coding-agent/)
- **Human approval:** Cline requests user confirmation before executing each tool call, particularly for file edits and shell commands. This is a "human-at-every-step" gating model rather than an approve-once-at-start model. — [levelup.gitconnected analysis](https://levelup.gitconnected.com/how-a-real-ai-agent-works-under-the-hood-8365eb8a96a5)
- **`attempt_completion` as explicit terminator:** When the agent considers the task done, it invokes the `attempt_completion` tool. This is an explicit, semantic loop terminator distinct from the model simply not calling any other tool. — [fast.io Cline internals](https://fast.io/resources/cline-coding-agent/)
- **Plan/Act modes:** Plan mode allows only read and search tools; file edits and shell commands are blocked. Act mode enables full tool access. Conversation history carries over between modes. Users can assign different models to each mode; the model switches automatically. — [docs.cline.bot/features/plan-and-act](https://docs.cline.bot/features/plan-and-act); [docs.cline.bot/core-workflows/plan-and-act](https://docs.cline.bot/core-workflows/plan-and-act)
- **Roo Code migration to native function calling:** Roo Code's deepwiki says native provider-side function calling replaced the XML system and is now the only supported method in Roo Code. — [deepwiki.com/RooCodeInc/Roo-Code/6.2-native-tool-calling-protocol](https://deepwiki.com/RooCodeInc/Roo-Code/6.2-native-tool-calling-protocol) *(third-party wiki; not confirmed against official Roo docs)*
- **Lineage:** Cline → Roo Code → Zoo Code / Kilo Code. The Roo Code design now ships as multiple fork variants. — [hussamahmedweb workshop page](https://hussamahmedweb.pages.dev/ai/ide-agents/cline-and-roo)
- Context management strategy (harness taxonomy): the harness paper classifies OpenCode's approach as "threshold compaction"; Cline is not separately profiled in the found abstract. No primary source on Cline's compaction strategy was found.

### Inferences
- The XML-then-approve pattern makes Cline's loop very transparent but slow: every tool call is a full round-trip including a human pause, which is better for trust and debugging but worse for throughput than approve-once harnesses.
- The switch from XML to native function calling in Roo Code was driven by reliability at scale; the XML approach was a good fit for 2024 models that weren't yet fine-tuned on function schemas.

### Gaps
- Exact behavior of `attempt_completion` (whether it triggers any validation before accepting, whether the user is shown the result) — not found in publicly fetched docs.
- Cline's context compaction strategy — not found in sources reached.
- Whether Cline itself (not Roo Code) has migrated to native function calling as of late 2026 — unclear; last confirmed state is XML.

---

## Cursor Agent (and Cursor CLI)

### Takeaway
Cursor's agent loop includes a live plan-file mechanism where a `cursor/plans/` markdown file is both the agent's working checklist and an editable artifact; background agents run in isolated Ubuntu cloud VMs with Git worktree isolation enabling parallelism; the loop termination and per-model harness tuning details remain largely unpublished.

### Cited Findings
- **Plan Mode (October 2025):** The agent asks clarifying questions, researches the codebase, drafts an editable plan file saved to `.cursor/plans/`, executes work, and updates the plan as constraints emerge. Plans are version-controlled so changes can be tracked and rolled back. — [cursor.com/blog/plan-mode](https://cursor.com/blog/plan-mode); [cursor.com/blog/dynamic-planning-agents](https://cursor.com/blog/dynamic-planning-agents)
- **Dynamic execution:** Plans are living artifacts; the agent "checks off tasks as it goes" and revises the plan when it discovers new constraints or when users refine intent. — [cursor.com/blog/dynamic-planning-agents](https://cursor.com/blog/dynamic-planning-agents)
- **Background (cloud) agents:** Run asynchronously in isolated Ubuntu cloud VMs with their own code workspace and dev environment. First noted around late 2025 (some sources say May, some late 2025). — [dev.to/jangwook_kim review](https://dev.to/jangwook_kim_e31e7291ad98/cursor-3-review-background-agents-and-the-agent-first-ide-7me); [madewithlove post on background agents](https://madewithlove.com/blog/using-cursor-background-agents.md)
- **Parallelism:** Cursor 2.0 supports up to 8 agents simultaneously using Git worktree isolation, per one third-party guide. — [digitalapplied dev.to guide](https://dev.to/digitalapplied/cursor-20-agent-first-architecture-complete-guide-31h0) *(third-party, unverified)*
- **Plan mode in cloud agents gap:** A forum feature request notes that Plan Mode is not a first-class feature inside cloud agents; using it requires running Plan Mode locally then sending the plan to the cloud — described as a workaround. — [forum.cursor.com](https://forum.cursor.com/t/plan-mode-in-cloud-agents/156357)
- **Docs:** `cursor.com/docs/agent/modes` lists agent modes but content was not retrieved. `cursor.com/help/ai-features/agent.md` is the official help doc. — [cursor.com/docs/agent/modes](https://cursor.com/docs/agent/modes); [cursor.com/help/ai-features/agent.md](https://cursor.com/help/ai-features/agent.md)

### Inferences
- The plan-file approach gives the agent a persistent, human-readable working memory that doubles as a steering document — a lightweight alternative to explicit compaction or summarization.
- The lack of public documentation on per-model harness tuning (e.g., how Cursor adjusts prompting for Claude vs. GPT vs. o-series) is consistent with it being a proprietary differentiator.

### Gaps
- Internal loop structure (how model calls are structured, finish-condition detection, doom-loop guards) — Cursor does not publish source or detailed engineering docs.
- Per-model harness tuning — no public primary source found.
- How reasoning model extended thinking is handled (whether thinking signatures are round-tripped, stripped, or summarized) — not publicly documented.
- Official loop terminator logic — not found.

---

## Amp (Sourcegraph / Amp Frontier Corporation)

### Takeaway
Amp uses a subagent Task tool for isolated, parallel work where each subagent has its own context window; the Oracle plugin is a read-only reasoning advisor that never edits files; and compaction (not handoff) is used when a subagent's context fills. Amp separated as an independent company in December 2025.

### Cited Findings
- **Corporate split:** Amp announced its separation as Amp Frontier Corporation, an independent research lab, in December 2025. — [ampcode.com/news/oracle](https://ampcode.com/news/oracle)
- **Subagent design (Task tool):** Each Task subagent runs in its own context window, starts from the main agent's instructions (not the full conversation), cannot talk to other subagents, and reports only its final summary to the main agent. Best for multi-step work that can be split, tasks with bulky output, and parallel work across code areas. Follow-up tasks to a still-running subagent arrive as extra instructions. — [ampcode.com/docs/models-and-subagents](https://ampcode.com/docs/models-and-subagents)
- **Oracle plugin:** Read-only plugin (`@amp/oracle`) that provides an `oracle` tool. The Oracle reviews code and advises on hard decisions but never edits files. Its model and `REASONING_EFFORT` are configured in the plugin file. — [ampcode.com/news/oracle](https://ampcode.com/news/oracle); [ampcode.com/docs/models-and-subagents](https://ampcode.com/docs/models-and-subagents); [dev.to Matt Tanner on Oracle](https://dev.to/matt_tanner_f9c36595644ad/how-to-use-the-oracle-in-amp-1i7g)
- **Oracle model history:** Launch announcement describes it as powered by OpenAI o3. Later coverage (dev.to, Matt Tanner) says it uses GPT-5. Current docs say Oracle uses the same model as the thread. This suggests model assignment has changed at least once. — [ampcode.com/news/oracle](https://ampcode.com/news/oracle); [dev.to Matt Tanner Oracle guide](https://dev.to/matt_tanner_f9c36595644ad/how-to-use-the-oracle-in-amp-1i7g) *(secondary; verify against current docs)*
- **Compaction (not handoff) in subagents:** When a Task subagent's context fills, Amp compacts it the same way it compacts a main thread. No handoff mechanism is described. — [ampcode.com/docs/models-and-subagents](https://ampcode.com/docs/models-and-subagents)
- **No token limit claim:** Amp's own site says the agent is unconstrained on token usage and will always use the best model(s). — [ampcode.com](https://ampcode.com) *(vendor marketing claim; treat with caution)*
- **Contradicting token data:** A 2025 review reported a 168k token context window with compaction options, contradicting the "no limit" framing. This review may be outdated. — [nibzard.com Amp review](https://nibzard.com/ampcode)
- **Model selection:** Subagents run the same model and reasoning effort as the thread that launched them. The user sets model and effort in the main model selector or leaves it on "Staff Pick." — [ampcode.com/docs/models-and-subagents](https://ampcode.com/docs/models-and-subagents)

### Inferences
- The Oracle-as-plugin design (read-only, never edits) keeps the second-reasoning-model concept clearly bounded: it is an advisor, not a co-pilot, reducing the risk of conflicting edits.
- Subagent isolation (own context window, only final summary returned) is a form of context-budget management: the main agent never pays the token cost of a subagent's intermediate steps.

### Gaps
- Exact loop terminator logic for the main thread and for Task subagents — not found in public sources.
- Whether Amp uses reasoning-signature round-tripping for Anthropic models or strips extended-thinking blocks — not found.
- The "no token limit" claim has no primary technical source; the 168k figure may be outdated.

---

## Hermes Agent (Nous Research), OpenHands (CodeAct), mini-SWE-agent

### Takeaway
Hermes Agent is a self-improving terminal agent with a learning loop; OpenHands uses an append-only event-stream architecture where agents are stateless observers of an immutable event log; mini-SWE-agent is a ~100-line bash-only harness that shows near-frontier performance with no orchestration overhead.

### Cited Findings

**Hermes Agent (Nous Research)**
- MIT-licensed, terminal-first agent for coding and general tasks, with persistent memory, agent-created skills, a messaging gateway to 21+ platforms, MCP support, built-in cron scheduling, and 60+ built-in tools. — [github.com/NousResearch/hermes-agent](https://github.com/NousResearch/hermes-agent); [hermes-agent.nousresearch.com/docs](https://hermes-agent.nousresearch.com/docs/)
- **Learning loop:** A closed loop curates memory, creates and refines skills during use, and recalls past sessions. — [hermes-agent.nousresearch.com/docs](https://hermes-agent.nousresearch.com/docs/)
- **Context strategy (harness taxonomy):** The arXiv harness paper lists Hermes under "lineage compaction" — a strategy that tracks which parts of history caused which edits and prunes by causal lineage. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Reasoning capture bug:** A reported Hermes issue (#30449) notes that DeepSeek's streamed reasoning is captured by the agent but discarded in the API server streaming pipeline, and that no DeepSeek branch exists for `reasoning_effort` injection. — [github.com/NousResearch/hermes-agent/issues/30449](https://github.com/NousResearch/hermes-agent/issues/30449)
- **Loop structure:** The arXiv paper describes Hermes as using a "budgeted loop with stop-guards" and a "three-tier prompt assembly with bit-perfect prefixes." Loop details not publicly documented beyond this. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Safety:** Hermes keeps a policy floor that survives YOLO (auto-approve) mode — enforced rules that cannot be bypassed even when the user has disabled per-step confirmations. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)

**OpenHands (CodeAct)**
- Architecture: three components — an agent abstraction (agent hub with 10+ agents), an event stream (append-only log of actions and observations), and a runtime that executes actions. The loop is: agent maps event history → action; runtime maps action → observation; observation is appended to the event stream. — [arXiv:2407.16741v3 (OpenHands paper)](https://arxiv.org/html/2407.16741v3)
- **CodeAct integration:** OpenHands' default generalist agent is built on CodeAct — actions are expressed as executable Python code rather than discrete tool schemas. The agent can call tools by importing and calling Python libraries, compose multiple operations in one code block, and self-debug by observing interpreter output. — [arXiv:2407.16741v3](https://arxiv.org/html/2407.16741v3); [CodeAct paper arXiv:2402.01030, ICML 2024](https://arxiv.org/abs/2402.01030)
- **V1 SDK redesign (November 2025):** Four decoupled packages replace the monolithic V0 architecture. The agent is stateless and event-driven; it orchestrates LLM queries, tool execution, and context management by observing the append-only event log. Context compression is handled by a pluggable condenser. — [arXiv:2511.03690v2](https://arxiv.org/html/2511.03690v2); [docs.openhands.dev/sdk/arch/events](https://docs.openhands.dev/sdk/arch/events)
- **Context strategy:** Pluggable condensation over the event history. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Safety:** "Ensemble defense-in-depth" is the harness paper's classification for OpenHands. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)

**mini-SWE-agent**
- Roughly 100 lines of Python for the agent class. Its only tool is bash. It does not use the model's tool-calling interface, so it works with any model. — [github.com/SWE-agent/mini-swe-agent](https://github.com/swe-agent/mini-swe-agent)
- **Linear history:** Every step appends to the message list; the trajectory and messages sent to the model are identical. No summarization or compaction. The repo README says: "Has a completely linear history — every step of the agent just appends to the messages and that's it." — [github.com/SWE-agent/mini-swe-agent](https://github.com/swe-agent/mini-swe-agent)
- **Loop terminators:** Cost and step limits only. No semantic completion check. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Performance:** Reports >74% on SWE-bench Verified with significantly faster startup than Claude Code. — [github.com/SWE-agent/mini-swe-agent](https://github.com/swe-agent/mini-swe-agent)
- **Design philosophy:** "One year later, as LMs have become more capable, a lot of this [harness scaffolding] is not needed at all to build a useful agent!" — [github.com/SWE-agent/mini-swe-agent README](https://github.com/swe-agent/mini-swe-agent)
- **Context strategy:** Unbounded linear history (no compaction, no pruning). — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)

### Inferences
- mini-SWE-agent's near-frontier performance with minimal scaffolding is evidence that model capability now dominates harness complexity for benchmark tasks; production systems add safety, UX, and extensibility at a cost that benchmarks don't capture.
- OpenHands' event-stream append-only design enables point-in-time replay and inspection, which is architecturally superior for debugging and fine-tuning data collection compared to stateful session objects.

### Gaps
- Hermes Agent loop terminator logic (beyond "budgeted loop with stop-guards") — full docs not retrieved.
- Whether OpenHands CodeAct replays reasoning signatures for Anthropic models or strips them — not found.

---

## Other Notable Harnesses in 2026

### Takeaway
Devin absorbed Windsurf to become the dominant cloud-first VM-per-agent harness; Zed introduced the Agent Client Protocol (ACP) as an open agent interoperability standard; most major harnesses have converged on a shared feature set (memory files, tools, background agents, subagent orchestration).

### Cited Findings
- **Devin / Windsurf merger:** Cognition acquired Windsurf in December 2025. On 2 June 2026 Windsurf's Cascade agent was rebranded Devin Desktop / Devin Local. Cascade end-of-life was July 1, 2026. Google separately hired much of Windsurf's senior team in a licensing deal. — [dev.to/a3e_ecosystem AI coding agents 2026](https://dev.to/a3e_ecosystem/ai-coding-agents-in-2026-from-pair-programming-to-autonomous-teams-4f7o); [tech-insider.org Cognition Devin](https://tech-insider.org/ie/cognition-devin-26-billion-2026/)
- **Devin architecture:** Each Devin agent runs in its own VM with a dedicated code workspace and development environment. Cloud-first, not IDE-bound. Teams can run multiple agents simultaneously. — [dev.to/a3e_ecosystem](https://dev.to/a3e_ecosystem/ai-coding-agents-in-2026-from-pair-programming-to-autonomous-teams-4f7o)
- **Zed ACP:** Zed created the Agent Client Protocol (ACP), an open standard for agent interoperability, later joined by Google (Gemini CLI) and JetBrains. Described as "LSP but for AI agents." Zed has approximately 88,975 GitHub stars as of 2026. — [dev.to/soulentheo coding CLIs mid-2026](https://dev.to/soulentheo/coding-clis-in-mid-2026-the-engineers-map-and-what-changed-in-30-days-23p4)
- **Convergence:** A 2026 commentary argues Claude Code, Codex, Copilot, Cursor, Devin, and Windsurf now share memory files, tools, background agents, and subagent orchestration, differing mainly in interface and model. — [dev.to/retran which AI tool wins](https://dev.to/retran/which-ai-tool-wins-wrong-question-3bg)
- **Harness anatomy study (arXiv:2609.00006, 2026):** Source-code analysis of eleven coding harnesses found 13 cross-cutting observations, 29 recurring design patterns, and 18 design recommendations. No agent runtime uses vector embeddings ("the field runs on hand-rolled async loops and deterministic retrieval"). SKILL.md skills appear in 9/11 systems; MCP in 8/11; ACP in 6/11. — [arXiv:2609.00006 (Harness Engineering, 2026)](https://arxiv.org/abs/2609.00006)

### Inferences
- The convergence of features suggests the competitive differentiation is shifting from "which tools does the agent have" to "how well does the harness handle long-horizon tasks, context budget, and model switching."
- ACP's adoption by Google and JetBrains suggests agent interoperability is becoming an infrastructure concern, analogous to LSP's normalization of editor-language-server communication.

### Gaps
- Void's agent loop — no sources found.
- Devin's internal loop structure (beyond "VM per agent, cloud-first") — not publicly documented.
- Zed's internal agent loop for its built-in AI features (distinct from ACP) — not found.

---

## Taxonomy: Loop Terminators

### Takeaway
Agent loop terminators fall into three main classes: implicit (no tool call = done), explicit semantic (a dedicated completion tool), and harness-enforced safety caps (step/cost/time limits and doom-loop detectors).

### Cited Findings
- **Implicit terminator ("no tool call = done"):** OpenCode breaks its `while (true)` loop when the final assistant message has finish reason other than `tool_calls` and no pending tool calls. This is the most common pattern in tool-calling harnesses. — [0bserver07 field guide – opencode](https://0bserver07.github.io/chimera/field-guide/opencode/)
- **Explicit semantic terminator:** Cline's `attempt_completion` tool is a dedicated tool call that the agent invokes to signal task completion. This is distinct from simply not calling any tool, since it carries a result message shown to the user. — [fast.io Cline internals](https://fast.io/resources/cline-coding-agent/)
- **Step/cost caps:** mini-SWE-agent uses step and cost limits as its only terminators. Oracle (locusagents.oracle.com) documents step limit, token budget, wall-clock limit, no-tool-call stop, and a specific-tool-called stop as five distinct terminator classes. — [github.com/swe-agent/mini-swe-agent](https://github.com/swe-agent/mini-swe-agent); [locusagents.oracle.com/concepts/termination](https://locusagents.oracle.com/concepts/termination/)
- **Doom-loop detection:** OpenCode's `processor.ts` detects repeated tool-call patterns. OpenClaw documents a post-compaction guard that aborts when the same tool-call pattern survives a compaction. — [anomalyco/opencode](https://github.com/anomalyco/opencode); [docs.openclaw.ai/tools/loop-detection](https://docs.openclaw.ai/tools/loop-detection.md)
- **Aider's reflection cap:** 3-round reflection limit is a soft loop guard on the edit-lint-test cycle, not a global step cap. — [How Aider Works Under the Hood (dev.to)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)
- **Plan-then-verify:** The arXiv harness paper lists "verify-on-stop" as a named design pattern, where a guard runs at agent termination to validate that the goal was achieved before accepting the stop. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Non-termination as failure mode:** One practitioner analysis identifies "the agent cannot tell it has gathered enough information" as a named non-termination failure mode. — [locusagents.oracle.com/concepts/termination](https://locusagents.oracle.com/concepts/termination/)

### Inferences
- Explicit completion tools (like `attempt_completion`) provide a natural point to inject validation logic (run tests, check diff) before the loop exits; implicit terminators (no tool call) don't.
- Doom-loop detectors and compaction loops can interact badly: if the doom-loop check runs before or after compaction, a repeated call that persisted across a compaction boundary may be invisible to the detector.

### Gaps
- Formal peer-reviewed taxonomy of loop terminators — none found; existing taxonomies are practitioner blogs and engineering docs.

---

## Taxonomy: ReAct vs. Tool Calling vs. CodeAct vs. Plan-Execute

### Takeaway
ReAct (2022) is the foundation pattern; native tool calling (function schemas) is the production default; CodeAct (ICML 2024) unifies tool use with code execution; Plan-then-Execute is an overlay on any of these; mini-SWE-agent shows bash-only code-as-action without CodeAct's Python interpreter framing.

### Cited Findings
- **ReAct (Yao et al., 2022):** Interleaved Thought/Action/Observation steps in the model's text output. All eleven harnesses in the arXiv study implement variations of it (Sec. 6.1). ReAct is "now the default loop in most agentic SDKs." — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006); [datasciencedojo.com agentic loops 2026](https://datasciencedojo.com/blog/agentic-loops-explained-from-react-to-loop-engineering-2026-guide/)
- **Native tool calling (function schemas):** Replaces text-parsed tool calls with structured provider-side function schemas. Roo Code migrated from XML to this. Cursor, OpenCode, and others use it natively. — [deepwiki.com/RooCodeInc/Roo-Code/6.2-native-tool-calling-protocol](https://deepwiki.com/RooCodeInc/Roo-Code/6.2-native-tool-calling-protocol)
- **CodeAct (Wang et al., ICML 2024, arXiv:2402.01030):** Agent actions are executable Python code, running in an interpreter. Up to 20% higher success rate across 17 LLMs vs. alternatives. The paper says this approach "subsumes discrete tool calling" since Python can call any tool. OpenHands' default agent is built on CodeAct. — [arXiv:2402.01030](https://arxiv.org/abs/2402.01030); [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Closest CodeAct-style example in harness study:** Codex (OpenAI) runs tool calls as V8-executed JavaScript, not Python, but shares the "code as action" unification principle. — [arXiv:2609.00006 Table 4](https://arxiv.org/abs/2609.00006)
- **Plan-Execute overlay:** Cursor Plan Mode, Cline Plan/Act, and OpenCode plan agent all implement a plan-first variant: the agent operates in a constrained (read-only or question-only) mode to produce a plan, then switches to full-access execution mode. This is an overlay on any loop style. — [cursor.com/blog/plan-mode](https://cursor.com/blog/plan-mode); [docs.cline.bot/features/plan-and-act](https://docs.cline.bot/features/plan-and-act); [anomalyco/opencode](https://github.com/anomalyco/opencode)
- **Bash-as-action (mini-SWE-agent):** bash is the only tool; it does not use the model's tool-calling interface. This is a code-as-action pattern without a Python interpreter — the shell replaces the interpreter. — [github.com/swe-agent/mini-swe-agent](https://github.com/swe-agent/mini-swe-agent)
- **Interleaved thinking:** The arXiv harness paper notes that systems designed for extended thinking (Claude 3.7, o-series) treat reasoning as a first-class content type alongside tool calls, rather than as invisible pre-processing. OpenCode stores reasoning traces as named message-part types. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006); [0bserver07 field guide – opencode](https://0bserver07.github.io/chimera/field-guide/opencode/)
- **Anthropic five workflow patterns:** Prompt chaining, routing, parallelization, orchestrator-workers, and evaluator-optimizer — cited in the harness paper and from "Building Effective Agents" (Anthropic, 2024). — [anthropic.com/research/building-effective-agents](https://www.anthropic.com/research/building-effective-agents); [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)

### Inferences
- Aider's deliberate non-use of tool calling (edit-format prose) is a third distinct category beyond ReAct and native function calling: edit-format text parsing. This makes it the most model-agnostic but requires the heaviest harness-side parsing.
- The Plan-Execute overlay is not a loop style per se but a mode-switching protocol that can sit above any loop style.

### Gaps
- No peer-reviewed comparative study of ReAct vs. CodeAct vs. function calling at scale in coding tasks (as opposed to general-purpose benchmarks) was found.

---

## Taxonomy: Reasoning Persistence Classes

### Takeaway
Three classes exist: (1) signed/encrypted round-trip required (Anthropic thinking signatures, OpenAI Responses API `encrypted_content`); (2) visible `reasoning_content` that must be dropped or causes provider rejections on replay (DeepSeek, Kimi/Moonshot); (3) reasoning as first-class structured message parts that persist and are summarized during compaction (OpenCode's approach). Model-switching mid-session is an unsolved problem across all harnesses.

### Cited Findings
- **Anthropic thinking signatures (class 1):** Each `thinking` content block carries a `signature` field. Replay is required only when the next turn includes a `tool_result`. The signature must round-trip byte-for-byte unchanged. Claude is "fussy" about cross-account or cross-model replay compared to OpenAI. — [docs.rs/clark-agent](https://docs.rs/clark-agent/0.2.0/src/clark_agent/reasoning.rs.html); [blog.cryptographyengineering.com/2026/05](https://blog.cryptographyengineering.com/2026/05/)
- **OpenAI Responses API `encrypted_content` (class 1):** Reasoning arrives as an opaque blob. Callers must opt in via `include: ["reasoning.encrypted_content"]`. Blobs can be replayed across different models and accounts (OpenAI is less strict than Anthropic here). Tampering produces API errors. — [blog.cryptographyengineering.com/2026/05](https://blog.cryptographyengineering.com/2026/05/); [Simon Willison's weblog (Aug 2026)](https://simonwillison.net/2026/Aug/11/stealing-reasoning-traces/)
- **DeepSeek / Kimi visible `reasoning_content` (class 2):** `reasoning_content` is visible text, not signed. DeepSeek-R1 fine-tuned on dropping prior thinking on turns without tool calls — this is part of its training. For turns with interleaved tool calls, reasoning spans need to remain attached. DeepSeek v4 is thinking-by-default and rejects replayed turns whose reasoning is missing (returns HTTP 400). Kimi 2.6 (Moonshot): when `reasoning_content` is dropped after the first tool call, the provider rejects the next request. — [docs.nvidia.com/dynamo agentic-harnesses](https://docs.nvidia.com/dynamo/v1.6.2/digest/agentic-harnesses); [forum.cursor.com Kimi 2.6 thread (May 2026)](https://forum.cursor.com/t/kimi-2-6-custom-model-provider-returned-error-error-message-thinking-is-enabled-but-reasoning-content-is-missing/159625/5); [github.com/construct-worlds/construct PR #1173](https://github.com/construct-worlds/construct/pull/1173)
- **Gemini thought signatures (class 1):** A flat opaque-bytes abstraction that works for Anthropic and OpenAI breaks Gemini because it collapses the attachment point. Gemini's thought signatures require a provider-specific round-trip. — [docs.rs/clark-agent reasoning.rs](https://docs.rs/clark-agent/0.2.0/src/clark_agent/reasoning.rs.html)
- **OpenCode first-class reasoning parts (class 3):** Reasoning traces stored as a named message-part type. During compaction, assistant reasoning is converted to labeled plain text `[Assistant reasoning]` and included in the summary input. — [OpenCode v2 Compaction Internals (dev.to)](https://dev.to/antonio_zhu_e726fd856cd86/opencode-v2-compaction-internals-2a5d)
- **Multi-block bug:** When a message has several Anthropic thinking blocks, some converters (openai-agents-python) keep only the final signature, discarding earlier ones. — [eth-sri.github.io openai-agents-python trajectory](https://eth-sri.github.io/assets/blog/fixedcode/openai_openai-agents-python-1779.traj.html)
- **Model-switching:** No harness in the sources found has a documented, clean strategy for switching reasoning models mid-session. Aider summarizes history when the edit format changes (a proxy for model switching), which may lose reasoning context. — [How Aider Works Under the Hood (dev.to)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)

### Inferences
- Class 2 (visible, must-drop) is the most dangerous for harness implementers because the required behavior (drop vs. keep) differs by provider and by turn type, and getting it wrong causes silent degradation (DeepSeek R1) or hard API errors (DeepSeek v4, Kimi).
- Anthropic's stricter cross-model/cross-account replay policy compared to OpenAI is a harness portability concern: code that works with OpenAI's opaque blobs may fail on Anthropic without provider-specific handling.

### Gaps
- GLM (Zhipu AI) reasoning handling — not found in sources.
- Exact Gemini thought signature replay semantics (beyond "it breaks with flat opaque-bytes") — not retrieved.
- How any production harness (OpenCode, Cursor, Amp) handles the transition when a user switches reasoning models mid-session — not publicly documented.

---

## Taxonomy: Context Strategies

### Takeaway
The harness anatomy study identifies six distinct context strategies: linear history (mini-SWE-agent), recursive summarization (Aider), pluggable condensation (OpenHands), threshold compaction with variants (seven systems), graph-based distillation (Gemini CLI), and persistent cross-session memory (Codex). Handoff and subagent isolation (Amp) are a seventh pattern not labeled in the taxonomy.

### Cited Findings
- **Linear history (unbounded):** mini-SWE-agent. No pruning; trajectory = messages. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006); [github.com/swe-agent/mini-swe-agent](https://github.com/swe-agent/mini-swe-agent)
- **Recursive summarization:** Aider. Old history summarized on coder-switch. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006); [How Aider Works Under the Hood (dev.to)](https://dev.to/masihmoafi/how-aider-works-under-the-hood-3ik7)
- **Pluggable condensation:** OpenHands V1 SDK. Condenser component works on the event history and is replaceable. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006); [docs.openhands.dev/sdk/arch/events](https://docs.openhands.dev/sdk/arch/events)
- **Threshold compaction variants (seven systems):** Gemini CLI (multi-stage pipeline), Mistral Vibe (middleware-triggered, two-tier, reactive), Hermes (lineage compaction), Pi (session-tree), OpenCode (anchored incremental summaries). — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Graph-based distillation:** Gemini CLI. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Persistent cross-session memory:** Codex (OpenAI) uses an agent-driven pipeline. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Subagent isolation (Amp):** Each Task subagent has its own context window; only the final summary is returned to the main agent. The main agent never pays the token cost of intermediate subagent steps. When a subagent's context fills, it is compacted in-place. — [ampcode.com/docs/models-and-subagents](https://ampcode.com/docs/models-and-subagents)
- **Tool-result pruning:** Listed in the arXiv paper as a named design pattern. No specific harness cited in found text. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Cache-dialect fanout:** Listed as a named design pattern in the arXiv paper. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Stateless full-history replay (Anthropic style):** Sends the full conversation on every request. Prompt-cache-friendly when content is append-only and stable prefixes are maintained (bit-perfect prefixes). — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Server-side state (OpenAI `previous_response_id`):** Responses API lets callers pass `previous_response_id` so the server reconstructs context, avoiding full replay. This is not used by any coding harness in the found sources; harnesses universally maintain client-side history. — *(no primary source found confirming harness use of `previous_response_id`)*

### Inferences
- The seven-way variation in compaction strategies among harnesses that use threshold compaction suggests this is an unsolved optimization problem with no consensus best approach.
- Anchored incremental summaries (OpenCode) and lineage compaction (Hermes) are the most semantically aware: they preserve causal structure rather than just recency.

### Gaps
- Whether any production harness uses `previous_response_id` — not confirmed.
- Comparative evaluation of compaction strategies on task success rate — not found in sources.

---

## Taxonomy: Human-in-the-Loop Styles

### Takeaway
The main styles are: approve-every-step (Cline original), approve-once/YOLO (most harnesses), plan-then-approve (Cursor plan mode, Cline Plan/Act), async steering (OpenCode steer/queue), and enforced floors that survive YOLO (Hermes). Sandboxing is orthogonal to approval style.

### Cited Findings
- **Approve-every-step:** Cline original design — human confirmation before each tool call. — [levelup.gitconnected analysis](https://levelup.gitconnected.com/how-a-real-ai-agent-works-under-the-hood-8365eb8a96a5)
- **Approve-once / YOLO:** OpenCode is "permissive by default" per the harness paper; Claude Code has an auto-approve mode. Hermes adds an enforced safety floor that survives YOLO. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Plan-then-approve:** Cursor Plan Mode (user edits plan before execution); Cline Plan/Act (user switches mode explicitly). — [cursor.com/blog/plan-mode](https://cursor.com/blog/plan-mode); [docs.cline.bot/features/plan-and-act](https://docs.cline.bot/features/plan-and-act)
- **Async steering (OpenCode):** Steer mode injects a message at highest priority mid-run; queue mode appends after current work. Neither requires stopping the agent. — [context7.com/anomalyco/opencode/llms.txt](https://context7.com/anomalyco/opencode/llms.txt)
- **Layered approval models:** Claude Code uses three permission layers; Codex uses four (including an LLM approval reviewer and native OS sandboxing). Gemini CLI offers four approval modes plus a cross-platform sandbox. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Minimal safety:** Aider and mini-SWE-agent have minimal built-in safety controls; Pi documents the absence of built-in controls as a design choice. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Anthropic's recommendation:** Checkpoints where the agent pauses for human input, plus sandboxed testing and guardrails for autonomous operation, with maximum step counts as a circuit breaker. — [anthropic.com/research/building-effective-agents](https://www.anthropic.com/research/building-effective-agents)

### Inferences
- Async steering (steer vs. queue) is a more sophisticated model than binary stop/go approval because it lets a human redirect a running agent without killing accumulated context.
- The enforced-floor pattern (Hermes surviving YOLO) addresses the risk that YOLO mode is set once and forgotten, leaving the agent without any safety check in future sessions.

### Gaps
- Empirical data on which approval model produces better task outcomes (fewer rollbacks, higher success) — not found.

---

## Taxonomy: Harness-Enforced Structure vs. Minimal Harness

### Takeaway
The harness anatomy paper (arXiv:2609.00006, 2026) finds that loop sophistication does not predict benchmark results; mini-SWE-agent's ~100-line implementation scores comparably to production harnesses on SWE-bench. Production systems differ primarily in safety, recovery, cost management, and extensibility — not in core loop complexity.

### Cited Findings
- **Key finding:** "Loop sophistication doesn't predict benchmark results. Much production code addresses safety, UX, and extensibility instead." — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **mini-SWE-agent performance:** >74% on SWE-bench Verified, comparable to production harnesses, with ~100 lines of Python. — [github.com/swe-agent/mini-swe-agent](https://github.com/swe-agent/mini-swe-agent)
- **98.4% harness, 1.6% model (secondary claim):** One 2026 commentary estimated that ~98.4% of a production agent (Claude Code) is harness infrastructure, with ~1.6% being the AI model. — [medium.com tech-stackups harness comparison 2026](https://medium.com/tech-stackups/coding-agent-harness-comparison-2026-claude-code-codex-amp-opencode-gemini-cli-pi-command-ba441d499bc3) *(secondary source; treat as illustrative)*
- **Ablation evidence (Lin et al.):** An ablation cited in the harness paper found that tools, middleware, and long-term memory drove gains, while the system prompt alone did not. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Policy migration:** The harness paper observes behavioral policy migrating from prompt prose to configuration files across the systems studied. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **Hooks, reminders, todo nudges:** Listed as "harness-enforced structure" examples. Claude Code uses hooks and system reminders; Hermes uses three-tier prompt assembly with bit-perfect prefixes. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **No vector retrieval:** "The field runs on hand-rolled async loops and deterministic retrieval" — no harness in the study uses vector embeddings for context retrieval. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)
- **SKILL.md > MCP:** SKILL.md skills appear in 9/11 systems; MCP in 8/11; ACP in 6/11, suggesting skill files are a more universal extension mechanism than MCP. — [arXiv:2609.00006](https://arxiv.org/abs/2609.00006)

### Inferences
- The convergence evidence suggests the industry is settling on a "minimal capable loop + heavy safety/extensibility shell" architecture, where the loop itself is not the differentiator.
- The move from prompt prose to configuration as the policy carrier has significant implications for auditing and reproducibility: configuration is inspectable and version-controlled in ways that prompt text is not.

### Gaps
- Terminal-Bench leaderboard comparisons by harness type — not found in search results (only SWE-bench data was found).
- Vendor engineering posts comparing harness designs (beyond the arXiv study) — Sourcegraph/Amp's engineering blog and the Cline blog were not fully retrieved.

---

*Research conducted December 2026. Sources dated 2024–2026; older material (ReAct 2022, CodeAct ICML 2024) flagged as foundational but potentially pre-dating current harness implementations. The arXiv paper arXiv:2609.00006 is the primary cross-harness source for taxonomy claims; it was available as an abstract + first 100k characters in HTML form and may contain additional taxonomy detail in sections not retrieved.*
