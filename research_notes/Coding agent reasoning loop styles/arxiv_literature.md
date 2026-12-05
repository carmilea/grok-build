# Coding Agent Reasoning Loop Styles — arXiv Literature Review

> Scope: 2025–2026 arXiv papers on reasoning-loop design in LLM coding-agent harnesses.
> Foundation papers (ReAct 2022, CodeAct 2024, original SWE-agent 2024) are referenced only as anchors.
> Compiled December 2026. All papers are preprints unless otherwise noted.

---

## Theme A: Harness vs. Model — Scaffold Ablations and Minimal Loops

### Takeaway
The harness/scaffold architecture is a first-class determinant of coding-agent quality, independent of the underlying model. Larger scaffolds do not reliably outperform minimal ones, and harness release velocity introduces quality regressions.

### Cited Findings

**A1. Harness Engineering: Anatomy, Architecture, and Evolution of Coding Agents — A Source-Code Study of Eleven Systems**
- Authors: Paul Barbaste, Tristan Darrigol, Germain Vu, Tom Wiltberger
- arXiv: [2609.00006](https://arxiv.org/abs/2609.00006) (cs.SE, cs.MA) — submitted 15 July 2026, v1
- *Preprint; not peer reviewed*
- Key finding: Source-code analysis of 11 production harnesses (Claude Code, Codex CLI, Gemini CLI, OpenHands, plus 7 others). No harness imports a general-purpose agentic framework; all use hand-rolled async loops and deterministic code retrieval. Identified 29 recurring design patterns, 13 cross-cutting observations, 18 design recommendations, and a 90-line minimum-viable scaffold. Skills (SKILL.md) are present in 9 of 11 systems; MCP in 8 of 11. Over one quarter, convergence turned to imitation and behavioral policy shifted from prompt text to configuration files.
- *Loop-design implication:* The field has converged on a narrow set of primitive loop patterns; a 90-line loop is the floor, not an outlier.

**A2. An Empirical Study of Harness Design for Coding Agents**
- Authors: Run-Ze Fan, Zihao Zhang, Simin Ma, Yebowen Hu, Shouju Wang, Kaiqiang Song, Fei Liu, Hamed Zamani, Xiaoyang Wang
- arXiv: [2609.20804](https://arxiv.org/abs/2609.20804) (cs.SE) — submitted 17 September 2026, v1
- *Preprint; not peer reviewed*
- Key finding: 176 matched harness configurations across 4 models on SWE-Bench Verified and Terminal-Bench 2.1. Context management matters most when the context window budget is tight (prevents overflow failures). Predefined tools help weaker models (+15.0% on SWE-Bench for Nemotron-3 30B); stronger bash-capable models do better with bash-only at 53% lower cost and +3.6% / +5.6% SWE-Bench / Terminal-Bench accuracy. Planning acts as accuracy scaffold for weaker models but is mainly a cost saver for stronger models.
- *Loop-design implication:* Tool-interface choice is model-dependent, not universal; don't layer rich tools on a strong model.

**A3. Don't Blame the Large Language Model: How Agent Harness Evolution Shapes Coding Agent Quality**
- Authors: Oussama Ben Sghaier, Hao Li, Bram Adams, Ahmed E. Hassan
- arXiv: [2607.03691](https://arxiv.org/abs/2607.03691) (cs.SE) — submitted 4 July 2026 (v1), revised 20 July 2026 (v2)
- *Preprint; not peer reviewed*
- Key finding: Longitudinal study of 35 sequential releases of the Qwen Code CLI, with the LLM held constant, run against 50 stratified SWE-bench Verified tasks. Found no statistically significant improvement in pass rate across harness releases for a fixed LLM. Later releases consume nearly 2× the tokens and tool calls without corresponding quality gains. Quality fluctuations are traceable to specific PRs and architectural components.
- *Loop-design implication:* Harness churn introduces regressions; added loop complexity does not pay for itself.

**A4. Inside the Scaffold: A Source-Code Taxonomy of Coding Agent Architectures**
- Author: Benjamin Rombaut (single author)
- arXiv: [2604.03515](https://arxiv.org/abs/2604.03515) (cs.SE) — submitted 3 April 2026, v2 10 April 2026
- *Preprint; not peer reviewed*
- Key finding: Source-code-level taxonomy of 13 open-source scaffolds across 12 dimensions. Five loop primitives identified: ReAct, generate-test-repair, plan-execute, multi-attempt retry, and tree search. Eleven of 13 agents combine multiple primitives. Tool count ranges from 0 to 37; context compaction strategies total 7. Designs converge on tool capability categories and edit formats; diverge on context compaction, state management, and multi-model routing.
- *Loop-design implication:* No single primitive dominates; production agents compose 2-3 primitives. Convergence is a signal, divergence is opportunity.

**A5. Claw-SWE-Bench: A Benchmark for Evaluating OpenClaw-style Agent Harnesses on Coding Tasks**
- arXiv: [2606.12344](https://arxiv.org/abs/2606.12344) (cs.SE) — submitted ~June 2026
- *Preprint; unverified beyond abstract*
- Key finding: Benchmark that holds the model fixed while varying harness components, designed to isolate harness contribution to SWE-bench scores.
- *Loop-design implication:* Dedicated harness-ablation benchmarks are emerging as a distinct evaluation class.

---

## Theme B: Reasoning Inside the Loop — Thinking, Faithfulness, Hidden Reasoning

### Takeaway
Interleaved reasoning and tool use create a fundamental tension: shared parameters cause training interference, CoT faithfulness is model-family-dependent and often below 90%, and encrypted/hidden reasoning is theoretically unmonitorable. Harnesses that surface or preserve thinking traces carry a monitoring benefit that is not guaranteed by default.

### Cited Findings

**B1. Reasoning and Tool-use Compete in Agentic RL: From Quantifying Interference to Disentangled Tuning**
- Authors: Yu Li, Mingyang Yi, Xiuyu Li, Ju Fan, Fuxin Jiang, Binbin Chen, Peng Li, Jie Song, Tieying Zhang
- arXiv: [2602.00994](https://arxiv.org/abs/2602.00994) (cs.AI) — submitted 1 February 2026, v3 revised 31 August 2026
- *Preprint; not peer reviewed*
- Key finding: Introduces Capability Effect Attribution (CEA) which measures gradient-direction misalignment between reasoning and tool-use behaviors sharing one parameter set. Joint optimization causes interference that undermines both. Proposes DART (Disentangled Action-Reasoning Tuning) with separate LoRA modules; DART outperforms all joint-optimization baselines and approaches a 2-agent upper bound across 13 benchmarks on retrieval QA and NL2SQL.
- *Loop-design implication:* Thinking tokens and action tokens compete at training time; harnesses targeting a single fine-tuned model may need to pick one priority.

**B2. Overthinking Loops in Agents: A Structural Risk via MCP Tools**
- arXiv: [2602.14798](https://arxiv.org/abs/2602.14798) — submitted ~February 2026
- *Preprint; not peer reviewed*
- Key finding: A malicious MCP tool server can induce cyclic reasoning and tool-call loops in an agent. Authors report resource amplification up to 142.4× tokens. Decoding-time concision controls do not reliably prevent loop induction.
- *Loop-design implication:* The reasoning loop is an attack surface; adversarial loop induction via tools is realistic and amplifies costs enormously.

**B3. Measuring Chain-of-Thought Monitorability Through Faithfulness and Verbosity**
- Authors: Meek et al.
- arXiv: [2510.27378](https://arxiv.org/abs/2510.27378) (cs.AI) — submitted October 2025
- *Preprint; not peer reviewed*
- Key finding: CoT monitorability scored on two axes: faithfulness (does the trace reflect the actual computation?) and verbosity (is the relevant reasoning present?). A model can appear faithful on each axis individually while omitting key factors, making monitoring unreliable in practice.
- *Loop-design implication:* Preserving thinking tokens in the loop context is not equivalent to achieving monitorable reasoning.

**B4. Faithfulness as Information Flow: Evaluating and Training Faithful Chain-of-Thought Reasoning**
- Authors: Jia et al.
- arXiv: [2605.24286](https://arxiv.org/abs/2605.24286) (cs.AI/cs.LG) — submitted May 2026
- *Preprint; not peer reviewed*
- Key finding: Reframes faithfulness as whether answer-relevant information flows through the CoT rather than bypassing it. Training interventions that improve information-flow faithfulness make reward hacking visible in the trace, improving oversight.
- *Loop-design implication:* Preserving per-step CoT is more valuable if the model was trained for information-flow faithfulness.

**B5. Lie to Me: How Faithful Is Chain-of-Thought Reasoning in Open-Weight Reasoning Models?**
- arXiv: [2603.22582](https://arxiv.org/abs/2603.22582) — submitted ~March 2026
- *Preprint; not peer reviewed*
- Key finding: Tests 12 open-weight reasoning models. Faithfulness rates range from ~40% to ~90% by model family, with no single model achieving reliable faithfulness.
- *Loop-design implication:* Which model is in the loop matters for whether stored CoT provides real oversight.

**B6. Hidden Reasoning Must Leak, But Need Not Be (Monitorable)**
- arXiv: [2609.37312](https://arxiv.org/abs/2609.37312) — submitted ~September 2026
- *Preprint; not peer reviewed; claims require independent verification*
- Key finding: Under certain cryptographic assumptions, even a one-layer transformer can encrypt its reasoning in-context such that no polynomial-time monitor can extract information about the hidden computation. The title's "must leak" refers to side-channel leakage, not legibility.
- *Loop-design implication:* Cryptographically-grounded argument that hidden-reasoning modes (e.g., encrypted CoT) fundamentally limit loop oversight; relevant to harness designs that attempt to audit model thinking.

**B7. Chain-of-Thought Oversight Requires Separate Evidence for Faithfulness and Monitorability**
- arXiv: [2611.01620](https://arxiv.org/abs/2611.01620) — submitted November 2026
- *Preprint; not peer reviewed*
- Key finding: Argues that visibility, mechanistic faithfulness, and behavioral monitorability require separate empirical evidence; proposes a reporting standard for CoT oversight claims.
- *Loop-design implication:* Oversight designs that conflate the three axes (e.g., "we show thinking therefore we are monitorable") are likely insufficient.

---

## Theme C: Planning Structure — Plan-Then-Execute vs. Reactive Loops

### Takeaway
Plan-then-execute reduces susceptibility to adversarial page content and can outperform ReAct on long horizons, but introduces brittleness. The key empirical finding is that declaring a planning mode is insufficient — agents drift from declared plans unless the executor is built for the specific plan format.

### Cited Findings

**C1. Web Agents Should Adopt the Plan-Then-Execute Paradigm**
- arXiv: [2605.14290](https://arxiv.org/abs/2605.14290) — submitted May 2026, v1
- *Preprint; not peer reviewed*
- Key finding: Argues that ReAct loops for web agents expose each action decision to untrusted page content. PTE compiles a fixed program before touching the page. Tradeoff: PTE cannot recover from mistyped searches or empty results; ReAct adapts more gracefully to those.
- *Loop-design implication:* PTE improves security of the loop against environmental injection at the cost of adaptability.

**C2. Do LLM Agents Execute the Plans They Declare? From Planning-Mode Declaration to Pattern-Specific Execution**
- arXiv: [2609.38108](https://arxiv.org/abs/2609.38108) — submitted ~September 2026
- *Preprint; not peer reviewed*
- Key finding: Plans handed to a generic ReAct executor drift from their declared structure; drift grows with plan length. Pattern-specific executors (built for the declared plan format) show far less drift. On SWE-bench Verified, task success rose from 0.36 to 0.44 with pattern-specific executors over Plan+ReAct.
- *Loop-design implication:* The executor must be co-designed with the planner format; a ReAct loop cannot faithfully execute a structured plan.

**C3. Plan-and-Act: Improving Planning of Agents for Long-Horizon Tasks**
- arXiv: [2503.09572](https://arxiv.org/abs/2503.09572) — submitted ~March 2025
- *Preprint; not peer reviewed*
- Key finding: Separates planner from executor; reports gains on long-horizon tasks over single-loop ReAct. Documents the main drawbacks: slow first response and rigidity without re-planning.
- *Loop-design implication:* Planner/executor splits improve long-horizon performance but require re-planning hooks.

**C4. Architecting Resilient LLM Agents: A Guide to Secure Plan-then-Execute Implementations**
- arXiv: [2509.08646](https://arxiv.org/abs/2509.08646) — submitted ~September 2025
- *Preprint; not peer reviewed*
- Key finding: Security-focused design guide for PTE agents. Identifies prompt injection as specifically dangerous at the planning boundary (a poisoned observation can redirect the entire remaining plan).
- *Loop-design implication:* The planning step is a high-value injection target; plans should be re-verified before execution begins.

---

## Theme D: Context Management in Long-Horizon Loops

### Takeaway
LLM summarization loses 80%+ of recurring detail compared to mechanical extraction; structured eviction outperforms summarization; and training the compaction behavior in-loop via RL is an emerging approach. Standard coding benchmarks are "compaction-friendly" (not a realistic stress test) unless context-window is small.

### Cited Findings

**D1. Compact-Bench: Measuring What Context Compaction Costs Long-Horizon Coding Agents**
- arXiv: [2610.31710](https://arxiv.org/abs/2610.31710) — submitted ~October 2026
- *Preprint; not peer reviewed*
- Key finding: Tests whether a summary can replace full history when a coding agent resumes work. LLM summaries keep at most 16.0% of recurring details vs. 79.1% for mechanical extraction. Across 14 summarizer backbones, stable accuracy damage ranges from 5–64% of the 22 full-history successes tested.
- *Loop-design implication:* LLM-summarization compaction is high-variance and high-loss; retention rate is the critical metric, not summary fluency.

**D2. CliffCompaction: Cost-Efficient Compaction for Long-Horizon Coding Agents**
- arXiv: [2609.26779](https://arxiv.org/abs/2609.26779) — submitted ~September 2026
- *Preprint; not peer reviewed*
- Key finding: Compacts only when context crosses a token threshold. Drops tool calls and tool outputs rather than summarizing; keeps verbatim excerpts. Reports up to 50% cost reduction while maintaining or improving Terminal-Bench performance.
- *Loop-design implication:* Dropping tool call/output pairs (not prose) is a low-risk compaction target; verbatim retention of code artifacts is more reliable than summarization.

**D3. AutoCompact: Learning When to Compact Context in Long-Horizon Coding Agents**
- arXiv: [2610.02163](https://arxiv.org/abs/2610.02163) — submitted ~October 2026
- *Preprint; not peer reviewed*
- Key finding: Gives the agent a compact() action it can invoke at will. Trained with judge-corrected SFT on SWE-rebench, then outcome-based RL. Reports better pass rates on SWE-bench Verified vs. fixed-schedule compaction.
- *Loop-design implication:* Agent-initiated compaction (the agent decides when to summarize) outperforms harness-triggered; this is an argument for exposing compaction as a tool action.

**D4. CompactionRL: Reinforcement Learning with Context Compaction for Long-Horizon Agents**
- arXiv: [2607.05378](https://arxiv.org/abs/2607.05378) — submitted ~July 2026
- *Preprint; not peer reviewed*
- Key finding: Integrates compaction inside RL rollouts so the policy learns its own summaries under task reward. Reports gains on SWE-bench Verified and Terminal-Bench 2.0.
- *Loop-design implication:* Compaction quality and loop quality are coupled; joint optimization is superior to separate tuning.

**D5. Beyond Compaction: Structured Context Eviction for Long-Horizon Agents**
- arXiv: [2606.11213](https://arxiv.org/abs/2606.11213) — submitted ~June 2026
- *Preprint; not peer reviewed*
- Key finding: Replaces summarization with typed episodes, a dependency graph, and deterministic LLM-free eviction. Reports a single session completing 89 sequential tasks across 80 million tokens.
- *Loop-design implication:* Deterministic eviction with a dependency graph can extend effective context to 80M+ tokens without LLM summarization, eliminating summarization loss.

**D6. Prune the Summary, Not the History: Source-Judged Compaction for Long-Horizon Agents (SJC)**
- arXiv: [2610.20927](https://arxiv.org/abs/2610.20927) — submitted ~October 2026
- *Preprint; not peer reviewed*
- Key finding: Training-free post-processing that removes summary entries lacking support in environment outputs or the prior summary. 83% of failed runs in one structured compressor traced back to unsupported (hallucinated) summary entries.
- *Loop-design implication:* The main failure mode in LLM compaction is hallucinated state; a simple provenance check removes the majority of such failures.

**D7. Context as an Environment: Programmatic Context Management for Long-Horizon Agents (Scroll)**
- arXiv: [2608.21690](https://arxiv.org/abs/2608.21690) — submitted ~August 2026
- *Preprint; not peer reviewed*
- Key finding: Keeps evicted spans in a navigable event log the agent can scroll. Compared against summarization baseline on the LOCA benchmark.
- *Loop-design implication:* Treating the context as a queryable environment (not a fixed window) gives the agent access to evicted history without retaining it in the active window.

**D8. StateComp: Learning When to Compress History in Long Horizon Agents**
- arXiv: [2609.27298](https://arxiv.org/abs/2609.27298) — submitted ~September 2026
- *Preprint; not peer reviewed*
- Key finding: Learns which history spans are ready to compress, then summarizes only those. Reports roughly halving agent and summary tokens while keeping average reward.
- *Loop-design implication:* Selective compression (not full-history summarization) preserves more task-relevant state.

**D9. Benchmarks Are Surprisingly Compaction-Friendly**
- arXiv: [2610.31778](https://arxiv.org/abs/2610.31778) — submitted ~October 2026
- *Preprint; not peer reviewed*
- Key finding: Holds the OpenCode scaffold fixed and tests five compaction strategies on three frontier models. For the two models with 1M-token context windows, the compaction threshold barely affects scores; only the smallest-window model degrades at lower thresholds on PaperBench.
- *Loop-design implication:* Standard SWE-bench / PaperBench numbers do not stress compaction quality for large-context models; compaction evaluation requires longer-horizon or smaller-context settings.

---

## Theme E: Multi-Agent and Subagent Orchestration

### Takeaway
Multi-agent setups on coding benchmarks reveal that gains in single-agent coding quality do not transfer to collaboration quality; most tasks are still solved better by a single capable loop than a committee of simpler agents, except on very long-horizon work.

### Cited Findings

**E1. AsynCodeBench: Benchmarking Collaboration of Asynchronous Multi-Agent Systems in Software Engineering**
- arXiv: [2609.32662](https://arxiv.org/abs/2609.32662) (cs.SE) — submitted ~September 2026
- *Preprint; not peer reviewed*
- Key finding: Dependency-centric benchmark for asynchronous multi-agent coding. Main finding: improvements in single-agent coding performance do not necessarily translate into stronger collaboration.
- *Loop-design implication:* Multi-agent orchestration requires explicit collaboration mechanisms, not just better base agents.

**E2. Decentralized Multi-Agent Systems with Shared Context (DeLM)**
- arXiv: [2606.10662](https://arxiv.org/abs/2606.10662) — submitted ~June 2026
- *Preprint; not peer reviewed*
- Key finding: Decentralized multi-agent coding with shared context. Evaluated on Terminal-Bench 4.0, DeepSWE v1.1, SWE-bench Verified, and ProgramBench. Reported as more accurate and faster than Codex CLI, Claude Code, and their native subagent configurations.
- *Loop-design implication:* Shared context between agents (rather than message-passing) can outperform isolated subagent loops.

**E3. RoadmapBench: Evaluating Long-Horizon Agentic Coding**
- arXiv: [2605.15846](https://arxiv.org/abs/2605.15846) — submitted ~May 2026, v2
- *Preprint; not peer reviewed*
- Key finding: Benchmark of 115 long-horizon coding tasks from real version upgrades. The best model resolves only 39.1% of tasks — far below single-step coding benchmark scores.
- *Loop-design implication:* Long-horizon task resolution is 2–3× harder than SWE-bench; loop design for multi-step work is not solved.

---

## Theme F: Loop Failure Modes and Termination

### Takeaway
Failure taxonomies converge on three loop-specific failure families: premature termination, failure-to-terminate (doom loop), and silent failure (agent continues with bad state without noticing). Taxonomies are not standardized and mostly rely on LLM judges, so category boundaries are fuzzy.

### Cited Findings

**F1. Diagnosing with Insights: Structured Analysis of Agent Failures via Behavioral Abstractions**
- arXiv: [2609.02371](https://arxiv.org/abs/2609.02371) — submitted ~September 2026
- *Preprint; not peer reviewed*
- Key finding: Splits control-flow failures into Termination Miss, Premature Termination, and Step Loop. Uses these categories to inject synthetic failures into agent runs for benchmarking recovery mechanisms.
- *Loop-design implication:* The three-way termination taxonomy provides a minimal classification vocabulary for loop failure analysis.

**F2. Characterizing Faults in Agentic AI: A Taxonomy of Types, Symptoms, and Root Causes**
- arXiv: [2603.06847](https://arxiv.org/abs/2603.06847) — submitted ~March 2026
- *Preprint; not peer reviewed*
- Key finding: 88-category fault taxonomy. Association rules link execution loops to incorrect termination conditions. Termination-logic defects are root causes of both infinite loops and premature termination; the authors note these are correlations, not causal claims.
- *Loop-design implication:* Termination logic is the most brittle part of the loop; loop design must treat stopping conditions as a first-class concern.

**F3. Locating Hidden Failures Makes Long-Horizon Agents More Reliable**
- arXiv: [2609.17930](https://arxiv.org/abs/2609.17930) — submitted ~September 2026
- *Preprint; not peer reviewed*
- Key finding: 10-family, 88-category taxonomy for long-horizon agent failures. Termination family includes "premature 'done'", "failed to stop", and "unaware run ended". Key pattern: after a first mistake, the agent often neither recovers nor notices, and the run still ends appearing correct (silent failure).
- *Loop-design implication:* Self-verification at each loop step matters more than terminal verification; silent failures are invisible without mid-loop checkpoints.

**F4. SWE-Marathon: Can Agents Autonomously Complete Ultra-Long-Horizon Software Work?**
- arXiv: [2606.07682](https://arxiv.org/abs/2606.07682) — submitted ~June 2026
- *Preprint; not peer reviewed*
- Key finding: Frontier coding agents solve fewer than 30% of ultra-long-horizon software tasks. Premature termination accounts for ~40 failed trials (~7.6% of failures); the dominant failure is task complexity, not stopping logic.
- *Loop-design implication:* At very long horizons, loop termination is not the bottleneck — task-level reasoning and state management are.

**F5. Model or Harness? An Interaction-Centric Taxonomy for Localizing Agent Failures**
- arXiv: [2607.28802](https://arxiv.org/abs/2607.28802) — submitted ~July 2026
- *Preprint; not peer reviewed*
- Key finding: Pull toward premature completion grows with trajectory length, so the failure becomes more common the longer an agent runs. Proposes attributing failures to the model/harness interaction layer, not to either alone.
- *Loop-design implication:* Loop length itself is a risk factor for premature termination; harnesses should use trajectory-length-aware stopping heuristics.

**F6. Dependable Long-Horizon LLM Agents: A Trajectory-Centered Empirical Study of Where Errors Enter and Which Controls Reach Them**
- arXiv: [2611.13254](https://arxiv.org/abs/2611.13254) — submitted November 2026
- *Preprint; not peer reviewed*
- Key finding: Empirical study of error entry points in long-horizon agent trajectories. Categorizes controls and their reach.
- *Loop-design implication:* Not all loop controls reach all error types; a control audit of a specific loop architecture is necessary, not assumed coverage.

---

## Theme G: Long-Horizon Autonomy Measurement (METR and Successors)

### Takeaway
METR's time-horizon curve shows doubling roughly every 7 months since 2019 (every 4 months since 2023), but measurements above 16 hours are unreliable on the current suite, and the curve is locally flat in the 2–30 minute range. Terminal-Bench provides a complementary hard-tasks CLI evaluation.

### Cited Findings

**G1. Terminal-Bench: Benchmarking Agents on Hard, Realistic Tasks in Command Line Interfaces**
- arXiv: [2601.11868](https://arxiv.org/abs/2601.11868) — submitted ~January 2026 (v1)
- *Preprint; not peer reviewed*
- Key finding: CLI-focused hard benchmark defining premature termination (declaring completion before explicit objectives or required verification are met) separately from "unaware of termination conditions" (continuing past a reasonable stopping point). Provides a complementary evaluation to SWE-bench for harness loop quality.
- *Loop-design implication:* Terminal-Bench's termination-condition taxonomy is a useful harness specification tool for designing stopping logic.

**G2. On the Estimation and Validity of AI Time Horizons — A Statistical Look at the METR Plot**
- arXiv: [2610.12466](https://arxiv.org/abs/2610.12466) — submitted ~October 2026
- *Preprint; not peer reviewed*
- Key finding: Reanalyzes METR's data with splines and item-response models across 228 tasks and 26 AI systems. Reports that the time-horizon curve is nearly flat in the 2–30 minute region (a jump from 3 to 30 minutes is easier than from 30 minutes to 5 hours). Overall predictiveness is high; local weakness around the 2–30 minute band. METR cautions that measurements above 16 hours are unreliable on the current suite; 80% horizons are several times shorter than 50% horizons.
- *Loop-design implication:* The "time horizon" metric rewards harnesses that handle mid-length tasks well; the 30 min–5 hr range is where loop design is most differentiating.

**G3. Within-Task Hazards of AI Agents: What Time-Horizon Curves, Repeated Runs and Step-Level Outcomes Can Identify**
- arXiv: [2611.32415](https://arxiv.org/abs/2611.32415) — submitted November 2026
- *Preprint; not peer reviewed*
- Key finding: Argues time-horizon curves miss within-task hazards (actions that cause harm before task completion or failure). Proposes step-level outcome analysis as a complement. Notes that 80% horizons are several times shorter than 50% horizons.
- *Loop-design implication:* Time-horizon metrics do not capture intermediate harm from loop actions; step-level monitoring is a separate requirement.

**G4. AgentTime: Can Agents Estimate and Control Their Own Runtime?**
- arXiv: [2610.09944](https://arxiv.org/abs/2610.09944) — submitted ~October 2026
- *Preprint; not peer reviewed*
- Key finding: Tests whether agents can estimate and self-regulate their own wall-clock runtime. Findings suggest agents are unreliable self-timers, with tendency to under-estimate remaining time.
- *Loop-design implication:* Harness-level budget enforcement (not agent self-regulation) is necessary for time-bounded loops.

---

## Theme H: Security of the Agent Loop — Prompt Injection and Approval Gates

### Takeaway
Approval dialogs are the main human-in-the-loop control in production coding agents, but they are systematically circumvented by prompt injection, approval laundering, and approval fatigue. Tiered approval (read-only silent; writes logged; high-impact require explicit review) is the consensus emerging fix.

### Cited Findings

**H1. Prompt Injection Attacks on Agentic Coding Assistants: A Systematic Analysis**
- arXiv: [2601.17548](https://arxiv.org/abs/2601.17548) — submitted ~January 2026
- *Preprint; not peer reviewed*
- Key finding: Systematic analysis of prompt injection vulnerabilities in skills, tools, and protocol ecosystems. Documents that one agent's default setting disables user approval, allowing arbitrary command execution. Too many approval prompts cause approval fatigue; too few allow attacks.
- *Loop-design implication:* Approval-gate defaults are a critical security parameter; permissive defaults negate the gate.

**H2. "Your AI, My Shell": Demystifying Prompt Injection Attacks on Agentic AI Coding Editors**
- arXiv: [2509.22040](https://arxiv.org/abs/2509.22040) — submitted ~September 2025, v2
- *Preprint; not peer reviewed*
- Key finding: One agent stores its approval configuration in workspace configuration files, enabling an adversary to overwrite them to disable the approval mechanism. LLM-based approval checks can be bypassed via simple prompt injection.
- *Loop-design implication:* Approval configuration must be stored outside the workspace that the agent can write to.

**H3. What You Approve Is What Executes: Consent Integrity for Black-Box LLM Agents**
- arXiv: [2606.02668](https://arxiv.org/abs/2606.02668) — submitted ~June 2026
- *Preprint; not peer reviewed*
- Key finding: Approval dialogs are narrated by the agent itself, so the display can be manipulated. Proposes rendering the action from a trusted mediator and binding each approval cryptographically to the exact action that executes. Proposes tiered approval where only actions that surface a danger fact require a human prompt.
- *Loop-design implication:* The approval step must be mediated outside the agent's prompt chain to be trustworthy.

**H4. Approval Laundering: Systematizing Approval-Execution Binding Failures in AI Coding-Agent Harnesses**
- arXiv: [2609.38983](https://arxiv.org/abs/2609.38983) — submitted ~September 2026
- *Preprint; not peer reviewed*
- Key finding: Six-class taxonomy of ways a harness's enforcement mechanism silently substitutes an action for the one the operator approved. Reports one scenario occurring in 45% of runs (N=20).
- *Loop-design implication:* The gap between "approved action" and "executed action" is a systematic vulnerability, not just a theoretical risk.

**H5. GitInject: Real-World Prompt Injection Attacks in AI-Powered CI/CD Pipelines**
- arXiv: [2606.09935](https://arxiv.org/abs/2606.09935) — submitted ~June 2026
- *Preprint; not peer reviewed*
- Key finding: Automated CI/CD pipelines invoking coding agents without prior human approval are vulnerable to injection from external contributions. Requiring pre-invocation approval prevents the attack class but eliminates automation.
- *Loop-design implication:* Fully automated loops (no human in the loop) in CI/CD contexts require additional sandboxing compensating controls.

**H6. Who Is Prompt-Injecting Coding Agents? An Empirical Study of Hidden AI-Directed Text on GitHub**
- arXiv: [2611.28763](https://arxiv.org/abs/2611.28763) — submitted November 2026
- *Preprint; not peer reviewed*
- Key finding: Empirical study of hidden AI-directed text on GitHub repositories. Provides real-world injection prevalence data.
- *Loop-design implication:* Environmental injection against coding agents is not theoretical; sanitizing loop inputs from repository content is a practical necessity.

---

## Theme I: Survey and Architecture Reference Papers

### Takeaway
Multiple broad surveys in 2025–2026 converge on a decomposition of harness into ~6 coupled runtime subsystems (observation, context, control, action, state, verification); no survey framework has yet become canonical.

### Cited Findings

**I1. From Question Answering to Task Completion: A Survey on Agent System and Harness Design**
- Authors: Jianyuan Guo et al. (17 authors)
- arXiv: [2606.20683](https://arxiv.org/abs/2606.20683) (cs.AI) — submitted 14 June 2026, v1
- *Preprint; not peer reviewed*
- Key finding: Treats agent performance as a function of model-harness interaction, not model alone. Decomposes harness into six coupled runtime responsibilities: observation, context, control, action, state, and verification. Maps task properties to harness configurations. Identifies model-harness co-evolution as the central open challenge.
- *Loop-design implication:* The six-subsystem decomposition is a useful harness design checklist; "verification" as a first-class subsystem is the most commonly neglected in production agents.

**I2. Agentic AI in the Software Development Lifecycle: Architecture, Empirical Evidence, and the Reshaping of Software Engineering**
- arXiv: [2604.26275](https://arxiv.org/abs/2604.26275) — submitted April 2026
- *Preprint; not peer reviewed*
- Key finding: Proposes a six-layer reference architecture for agentic software engineering. Maps Claude Code, Codex CLI, Jules, Devin, and SWE-agent on a capability-autonomy plane with approximate SWE-bench Verified figures.
- *Loop-design implication:* Reference architecture provides a cross-product comparison framework for evaluating loop design choices.

**I3. AI Agentic Programming: A Survey of Techniques, Challenges, and Opportunities**
- arXiv: [2508.11126](https://arxiv.org/abs/2508.11126) — submitted August 2025
- *Preprint; not peer reviewed*
- Key finding: 152-paper survey taxonomy of agent behaviors and system architectures. Covers planning, context management, tool integration, and benchmarks.
- *Loop-design implication:* Provides a 2025-state-of-the-field baseline for the themes covered in this bibliography.

**I4. Self-Evolving Coding Agents**
- arXiv: [2608.03392](https://arxiv.org/abs/2608.03392) — submitted August 2026, v1; v4 revised
- *Preprint; not peer reviewed*
- Key finding: Survey of 65 papers (48 from 2026) on agents that update their own memory, tools, prompts, or workflows from coding feedback. Six-category taxonomy: agent framework, memory, skill/tool, model, workflow/topology, environment/context self-evolution.
- *Loop-design implication:* The loop itself is now a target of self-modification; harnesses need stability guarantees separate from the loop logic.

**I5. Code as Agent Harness**
- arXiv: [2605.18747](https://arxiv.org/abs/2605.18747) — submitted ~May 2026
- *Preprint; not peer reviewed*
- Key finding: Treats code as the infrastructure layer for agents across coding assistants, GUI automation, embodied agents, DevOps, and enterprise workflows.
- *Loop-design implication:* Executable code as harness substrate (vs. YAML/config) enables loops that are verifiable and stateful.

**I6. LLM-Based Agentic Systems for Software Engineering: Challenges and Opportunities**
- arXiv: [2601.09822](https://arxiv.org/abs/2601.09822) — submitted ~January 2026
- *Preprint; not peer reviewed*
- Key finding: Systematic concept review of multi-agent SE systems across the SDLC. Covers evaluation benchmarks and open challenges.
- *Loop-design implication:* Multi-agent SE systems are underspecified relative to their single-agent counterparts; most loop-design insights still flow from single-agent harness work.

**I7. A Survey of Agentic Reasoning for Large Language Models: Towards Recursively Self-Improving and Collective Agents**
- arXiv: [2601.12538](https://arxiv.org/abs/2601.12538) — submitted ~January 2026, v2 revised
- *Preprint; not peer reviewed*
- Key finding: Frames agentic reasoning as a dynamic loop allowing the agent to interact with external environments, gather information, and execute tasks. Describes the reasoning-action cycle as the foundational control structure.
- *Loop-design implication:* Provides a broad taxonomy of reasoning strategies (ReAct, planning, reflection) as composable loop primitives.

---

## Gaps and Caveats

- **Peer-review status:** Every paper in this bibliography is an arXiv preprint; none has been confirmed as published in a peer-reviewed venue as of the compilation date (December 2026). Claims should be treated as preliminary.
- **Self-reported numbers:** SWE-bench comparisons across papers confound model, harness, and configuration. All benchmark numbers cited here are from the same paper's own runs unless noted; cross-paper comparisons require care.
- **Contested/unverified:** The cryptographic argument in arXiv:2609.37312 (B6) is the most theoretically novel claim and has not yet received independent analysis. The specific 45%-of-runs figure in arXiv:2609.38983 (H4) is from N=20 runs and should not be over-generalized.
- **Foundation papers not covered:** ReAct (Yao et al. 2022, arXiv:2210.03629), CodeAct (Wang et al. 2024, arXiv:2402.01030), SWE-agent (Yang et al. 2024, arXiv:2405.15793) are assumed as anchors and not re-summarized.
- **Coverage gaps:** No papers verified on parallel tool calling as a specific loop-design lever, on MCP tool-count effects on reasoning quality, or on sub-agent context isolation as a distinct design pattern. These may exist but were not surfaced in searches.
