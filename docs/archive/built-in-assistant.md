> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Built-in AI assistant and companion

Status: phases A0–A5 were implemented 2026-11-19 to 11-20 and released in
1.3.10; Hailo-Ollama was added as a provider in 1.4.1. Not yet tried against a
real cloud provider or a real Claude Code on the Pi. No REST route was made for
`find_by_person`; the tool exists for MCP and the assistant. The user's
decision: option 1, MBL runs the agent itself. It should work with an API key
from most providers and also be able to use an agent framework (Hermes, Claude
Code). External MCP agents remain an option.

User documentation: [AI assistant](../book/src/assistant.md) and
[AI Watch Companion](../book/src/ai-companion.md).

## Goals

1. **The companion chat answers without an external agent running.** When the
   viewer writes, presses Comment now or a scheduled comment is due, MBL calls a
   model itself.
2. **A global chat everywhere in the app**, also without playback. Examples:
   "Is there a series I should watch based on my history?" and "I like actor X,
   is there more with them in the library?".
3. **Works with most providers**, including local models, so nothing needs to
   leave the home network if the user does not want it to.

## What already existed

- `CompanionService::wait_for_events` gives events (viewer message, `requested`,
  `scheduled`) with `live_context`. The built-in agent uses the same source as
  external agents.
- `mbl_mcp::tools::all_tools()` and `tools::execute()` run all MCP tools in
  process with a `Caller` (`Actor` + scopes). ACLs, age limits and spoiler
  filters already apply there.
- `reqwest` is in the workspace. Secrets (Radarr/Sonarr and others) are stored in
  `settings` in plain text, per the 2026-11-16 decision.
- There was no tool for "titles with person X". `item_people`/`people` exist in
  the database but there was no path from a person to titles.

## Architecture

New crate `mbl-agent` (provider layer); the agent loop lives in
`mbl_mcp::assistant` and is wired in `mbl-server/src/app.rs`.

```
           +-------------------+        +-----------------------+
 web ----> | REST /assistant/* | -----> | AssistantRunner       |
           +-------------------+        |  - conversation loop  |
 companion wake (wait_for_events) ----> |  - tool calls         | --> mbl_mcp::tools::execute
                                        |  - budget/limits      |     (the viewer's Actor)
                                        +-----------+-----------+
                                                    |
                                     +--------------+---------------+
                                     | Provider                     |
                                     |  OpenAI-compatible           |
                                     |  Anthropic                   |
                                     |  Command (Claude Code etc.)  |
                                     +------------------------------+
```

### Providers

Two wire protocols cover nearly all providers:

| Adapter | Covers |
|---|---|
| **OpenAI-compatible** (`/v1/chat/completions` with `tools`) | OpenAI, Google Gemini (OpenAI-compatible endpoint), OpenRouter, Groq, Mistral, DeepSeek, Together, xAI, Azure OpenAI, and locally Ollama, LM Studio, vLLM, llama.cpp server and `hailo-ollama` on the Pi |
| **Anthropic Messages** (`/v1/messages`) | Claude |
| **Agent program** (phase A5) | Claude Code (`claude -p` with a generated MCP configuration), Hermes or another framework that takes a prompt and an MCP server |

- Settings: `assistant_enabled`, `assistant_provider`, `assistant_base_url`,
  `assistant_api_key`, `assistant_model`, `assistant_effort`,
  `assistant_command`, and the role scopes `assistant_scopes_admin` and
  `assistant_scopes_user`.
- The admin view has presets (Anthropic, OpenAI, Gemini, OpenRouter, Groq,
  Mistral, DeepSeek, Ollama, LM Studio, Hailo-Ollama, custom). A preset fills in
  the base URL and suggested models; **Test** makes a short call and shows the
  answer and whether tools work.
- Models without tool support get ready-made context in the prompt instead of
  tools. The answers are simpler but still work.
- Streaming answers (SSE) in both adapters, so the global chat shows text while
  it is written.

### Tools and permissions

- The agent always runs as **the viewer who asks** (their `Actor`). ACLs, age
  limits and library assignments follow automatically.
- The companion gets a fixed read-only list: `explain_scene`, `get_item`,
  `get_children`, `search_media`, `find_by_person`, `get_spoiler_free_recap`,
  `search_scenes`, `get_watch_history`. The chat gets every MCP tool the role's
  scopes allow (changed in 1.3.10 from a fixed list; `read` is always included,
  other users can never get admin/users/remote).
- New MCP tool `find_by_person` (name → titles in the library with role and
  character, permission-filtered), also used by external agents.
- The chat is told to describe a change and wait for a yes, and to use
  `dry_run`. `play_here` (chat only, needs playback) starts a title in the
  browser.
- Metadata and the viewer's text are data, not instructions. The system prompt
  says so, and tool results are marked as untrusted.

### Spoiler protection

- The companion only gets dialogue up to the position (`live_context` already
  guarantees it) and only `get_spoiler_free_recap`, not raw summaries of later
  episodes.
- The system prompt forbids revealing plot after the current position. A test
  checks the prompt contains the rule. That the model obeys cannot be proven;
  this is documented.

### Limits and privacy

- Per user: 60 answers per hour and at most 6 model calls per answer (the last
  without tools); tool results are cut at 12,000 characters. Calls are logged in
  the MCP audit log with client `mbl-assistant`.
- Managed profiles (children) cannot use the assistant.
- The admin view says clearly that titles, history and dialogue are sent to the
  chosen provider, and suggests a local model for those who do not want that.
- The key is never returned by the API and is part of backups, like the Arr keys.

## Phases

| Phase | Content | Done when |
|---|---|---|
| **A0** Provider layer | `mbl-agent` with OpenAI-compatible and Anthropic adapters, streaming, settings, admin view with presets and connection test | Tested against a fake server (both protocols, tool calls, errors, timeouts) — done; a real provider is not tried |
| **A1** Agent loop | Tool loop with allowlist, the viewer's `Actor`, step limit, budget, audit, `find_by_person` | Integration test: question → tool call → answer, permissions, step limit — done |
| **A2** Built-in companion | Background task per active session: joins as "MBL" and answers viewer messages, `requested` and `scheduled` via `wait_for_events`. Off when the assistant is off; steps aside for external agents | Done; since 1.4.3 it starts with playback when comments are on |
| **A3** Global chat | Tables `assistant_conversations`/`assistant_messages` (migration 0020), SSE chat route, panel from the top bar, loaded lazily | Done |
| **A4** Actions | Titles in answers become cards with Play and View; quick questions in the player chat | Done (migration 0021) |
| **A5** Frameworks | Agent-program provider: runs Claude Code/Hermes with a generated MCP configuration and a short-lived token for the viewer | Done; tried with a script, not with real Claude Code |

## Open questions (answered)

1. Which provider to try first? Still open: needs a key, or a local Ollama.
   Hailo-Ollama handles small models (Qwen 1.5–3B) but probably not reliable
   tool calls.
2. Should the companion be allowed to pause playback while it explains? No, not
   in the first version.
3. Release: the assistant went into 1.3.10, by the user's decision.

## Risks

- **JS budget**: the chat panel and admin view are loaded lazily; the initial
  bundle is about 107 KB of 150 KB gzip.
- **Small local models** make poor tool calls. Hence the mode without tools, and
  the connection test shows whether tools work.
- **Cost** with cloud providers: the hourly limit per user, and the "often"
  frequency gives roughly 40 calls per hour and session.
- **The Pi's memory** with local models while transcoding: calls should step
  aside for playback, as scan jobs already do.
