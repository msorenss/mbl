# AI assistant

MBL has a built-in assistant: a chat panel in the top bar, and the companion
that answers in the player chat (see [AI Watch Companion](ai-companion.md)).
It is off until an administrator turns it on. Questions typed in the command
palette (`Ctrl+K`) that match nothing else become **Ask the assistant: "…"**.

## Choosing a provider

**Administration → AI → Assistant**:

- **Anthropic** (Claude), **OpenAI**, **Gemini**, **OpenRouter**, **Groq**,
  **Mistral** and **DeepSeek** need an API key from the provider.
- **This server's NPU** (shown when the server has a Hailo-10H) runs a small
  language model on the board, with nothing else to install, see
  [The assistant on the NPU](hailo-setup.md#the-assistant-on-the-npu).
- **Ollama**, **LM Studio** and **Hailo-Ollama** run on your own machines and
  need no key. Hailo-Ollama runs small language models on a Hailo-10H, see
  [Setting up a Hailo NPU](hailo-setup.md#language-models-with-hailo-ollama).
- **Custom server** takes any OpenAI-compatible address.
- **Claude Code** and **Other agent program** run a program on the server
  instead of calling a model directly (see below).

**Fetch models** lists the provider's models; **Test** sends a short question
and checks whether the model can use tools. Effort (for models that support
it) and on/off are set on the same card. The key is stored on the server and
never shown again; **Remove key** deletes it.

What you write, and what the assistant reads from your library to answer, is
sent to the chosen provider. With a local provider it stays in the house.

## Using the chat

The chat keeps your last 50 conversations; nobody else can read them. Answers
stream in as they are written and are saved even if you close the page.
Titles the answer mentions are linked under it, with **View** and, for films,
episodes and tracks, **Play**. **Talk** and **Read replies aloud** work as in
the player chat ([Speech and voices](speech.md)).

**Add a picture** (or pasting one into the box) sends up to four pictures with
a question, for example a screenshot or a photo of a film poster. The browser
scales them to at most 1568 px and sends them as JPEG; the server accepts JPEG,
PNG, WebP and GIF up to 4 MB each and checks that each file is what it says.
Pictures go to the model with that one question and are not saved, so later
questions in the conversation do not include them. The model must be able to
see pictures (Claude, GPT-4o and later, Gemini, or a vision model in Ollama).
When the assistant is an agent program, the button is not shown: programs only
get text.

The assistant can answer at most 60 questions per person per hour. Managed
profiles cannot use it.

## What the assistant may do

Under **What the assistant may do**, an administrator chooses which kinds of
tools the chat gets, separately for administrators and for other users:
playback, libraries and collections, Live TV, and for administrators also
users, remote access or everything. Reading is always on. Other users can never
get admin, user or remote tools, and the assistant never has more rights than
the person asking.

The assistant is told to describe a change and wait for your yes before making
it, and to use `dry_run` where a tool has one. With playback allowed it can
start a title in your browser or on another device. The player's companion only
reads.

All tool calls go through MBL's [MCP tools](mcp-ai-agents.md) as the person
asking, and are logged in the MCP audit log (client `mbl-assistant`).

## An agent program as the assistant

Instead of a model, choose **Claude Code** or **Other agent program** and enter
a command line. It is split without a shell; `{mcp_config}` is replaced with a
file path and `{mcp_url}` with the server's MCP address. For each answer MBL:

1. creates a temporary read-only API token for the person asking (15 minutes),
2. writes an MCP configuration file with it (readable only by the server),
3. runs the command with the question on standard input and the variables
   `MBL_MCP_URL`, `MBL_MCP_TOKEN` and `MBL_MCP_CONFIG` set,
4. shows what it prints (at most 8,000 characters; it may take up to three
   minutes), and
5. revokes the token and removes the file, whatever happened.

The suggested Claude Code command is:

```
claude -p --mcp-config {mcp_config} --strict-mcp-config --allowedTools mcp__mbl --output-format text
```

Claude Code must be installed and signed in for the user the server runs as.
