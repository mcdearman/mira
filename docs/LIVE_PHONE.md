# Mira Live: a game on a phone, changed by an agent elsewhere

Mira Live is the engine on an Android phone, as a live view of a game that an agent works on
while you play it. The game fills the screen, with a strip along the top to pause it, step it
a frame, go back two seconds, and see the frame it is on and whether it is linked. An agent
working elsewhere (a Claude Code session in the cloud, say) reaches the same game through a
relay, with every tool of [MCP.md](MCP.md): it sees what you see, reads and changes the
scene, and you see each change as it is made.

```
phone (Mira Live)  ──WebSocket, out──▶  mira-relay  ◀──MCP over HTTP──  agent
```

A game serves MCP on its own machine only ([MCP.md](MCP.md#keeping-it-to-this-machine)), and
a phone has no address an agent could reach anyway. So the game on the phone connects out to
a relay and keeps the connection, making it again whenever it drops; the relay serves the
game's tools to agents and passes each request to the phone and its answer back, and what the
game tells as it happens (failures, scripts built, signals changed) to agents that listen.

## The relay

`crates/mira_relay` is the relay, `mira-relay`: one program with no other parts.

```sh
cargo run --release -p mira_relay -- --listen 0.0.0.0:7890
```

Phones connect to `/phone`, agents to `/mcp` (the protocol's HTTP transport, as the game's
own server); `/status` says whether a phone is connected. Each side brings its own token as
`Authorization: Bearer <token>`: the phone the relay's phone token (`MIRA_RELAY_PHONE_TOKEN`),
agents its agent token (`MIRA_RELAY_AGENT_TOKEN`). One left unset is made up as the relay
starts, and printed. One phone at a time: a phone that connects takes the place of the one
before.

```sh
claude mcp add --transport http mira http://<relay>:7890/mcp --header "Authorization: Bearer <agent token>"
```

The relay speaks plain HTTP and WebSocket. Anyone with the agent token can change the game,
and the tokens cross the network with every request, so put it behind TLS (a reverse proxy
that gives it `https://` and `wss://`), or on a private network such as Tailscale, anywhere
but a test.

## The phone

`android/mira_live` is the app: the starter scene of the engine app, with the strip, linked to
the relay that `link.conf`, in the app's own files, names:

```
url=wss://relay.example/phone
token=<the relay's phone token>
device=Pixel 8
```

On a debug package adb can write it:

```sh
CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo apk build -p mira_live --target aarch64-linux-android
adb install target/debug/apk/mira-live.apk
printf 'url=wss://relay.example/phone\ntoken=...\ndevice=Pixel 8\n' >link.conf
adb push link.conf /data/local/tmp/link.conf && adb shell chmod 644 /data/local/tmp/link.conf
adb shell run-as dev.mira.live mkdir -p files
adb shell run-as dev.mira.live cp /data/local/tmp/link.conf files/link.conf
```

Any game links the same way: `App::link_mcp(url, token, device)`, or `MIRA_LINK`,
`MIRA_LINK_TOKEN` and `MIRA_LINK_DEVICE` with `DefaultPlugins`. `App::link_state` says where
the link stands, and the `Linked` resource says the same to what runs in the game. A game
linked without serving MCP on its machine first serves it on a free loopback port, with a
token of its own, which the link passes through.

## Tried on an emulator

The "Mira Live" workflow packages the app, starts the relay on the runner and the app on an
emulator, linked to it, and has an agent ([`agent.py`](../android/mira_live/agent.py)) look
at the game through the relay and move a wall in it, saying how long each step took. It keeps
pictures of the screen before and after, and the game's own screenshots.

## What isn't here yet

- Changing a script from the phone: scripts are built ahead of time for a phone. Next is
  building them to Cut for Glade's JIT on the phone (see the Mira Live plan).
- Prompting from the app itself: for now the agent is prompted elsewhere, in the Claude app
  beside the game.
- A way to give the app `link.conf` on the phone itself, rather than with adb.
- Touch controls for the starter scene, which walks with keys and turns with the mouse.
