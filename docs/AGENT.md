# Agent mode

A window in which an AI agent such as Claude Code can use the web while you watch. It is
**experimental and off**. You turn it on in the settings under "Experimental"; after that,
"Agent mode…" is in the menu. `bench agent` holds the attacks that were tried on it.

## How it works

- The window is a program of its own, with an empty profile that is deleted when it closes. It
  has no access to your tabs, history, passwords or signed-in sites.
- The agent starts `dash.exe --agent-bridge`, which speaks the Model Context Protocol (MCP) on
  its standard input and output. The bridge reaches the window through a Windows pipe for your
  account only. There is no remote debugging port and no port for the agent, and no API key is stored.
- The page engine of this window reaches the internet only through a small part of dash, which
  listens on this PC (`crates/engine/src/gate.rs`). It checks where every name leads. Another
  program on this PC could use it too, but only to go where it can go anyway. Pages have no
  WebSocket, WebTransport or WebRTC here, because dash could not see what goes through them.
- Each window makes a new secret. It lies in a file of your account while the window is open,
  and is worth nothing afterwards. One agent can be connected at a time.
- The tools: open, read as Markdown, find, click, type, scroll, screenshot, tabs, wait. None
  runs scripts, and none reads files.

To connect Claude Code, run the command that the window shows once:

    claude mcp add dash -- "C:\path\to\dash.exe" --agent-bridge

## What you are asked about

Signing in, sending, posting, buying, deleting, downloading, agreeing, submitting any form,
pressing Enter, opening a place on your own network, and:

- **Typing.** dash cannot know where an agent has a text from. So it asks before every text that
  this same site has not shown the agent in this session: your words, text from another site, and
  anything the agent made up. The question shows the whole text, the field and the site.
- **Opening an address that carries text**, unless this session has shown the agent that address.

The question is beside the page, where no page can draw. It shows the action, the site, the button
and what is in the form. "Don't allow" is the main button. "Allow once" lets one thing
through to the site that is named, within five seconds. It does not react for the
first 0.7 seconds, so that a click meant for something else is not a yes.

There are two walls. dash judges what a button says and does before it is pressed. And whatever
the button is called, the engine holds a form until you answer and refuses what a script sends
in the background.

The agent can never enter passwords, codes or card numbers, choose files, start other programs
or use the camera, microphone or location. "Take over" lets you do such a step yourself.

**Don't give the agent passwords, codes or private text.** dash says so before you turn agent mode
on, and again in the empty window. The questions make a leak visible. They cannot make it
impossible.

## Pause, Take over, Stop

"Pause" ends the step that runs; the next one waits. "Take over" gives the page to you, without
the walls. "Hand it back" asks first, because the agent then works in every account that you
signed in to. "Stop" ends the session for good: the secret is deleted.

## What it cannot do

A page can lie to an agent, and what you allow an agent to type is the page's at once. No program can fully prevent that. Leave it off
unless you want to experiment.
