---
name: model-selection-gate
description: >-
  Before starting any non-trivial implementation, refactor, or deep-dive analysis task,
  recommend the best Gemini model tier to the user and wait for them to switch models
  and confirm before beginning execution.
---

# Model Selection Gate

Before starting any multi-step coding, architecture, or deep-analysis job in this repository:

1. **Do NOT start executing code edits or heavy analysis immediately.**
2. First, review the user's request briefly and confirm scope/questions if any.
3. **Recommend the most suitable model** in plain human-readable names (e.g., `Gemini Helium (Medium)` for quick targeted edits, `Gemini Carbon (High)` or `Gemini Neon (High)` for multi-crate engineering, architecture analysis, or complex features).
4. **Pause and wait** for the user to switch the model (if they want to) and say to proceed (e.g., "go" / "run" / "start").
5. Once the user confirms, begin the work cleanly.

## Readiness Check Shortcut
- When the user asks **"you ready?"** / **"are you ready?"**, reply simply **"Ready!"** and do **NOT** start the job.
- Wait until the user explicitly says **"start"** (or "go" / "run") before beginning execution.
