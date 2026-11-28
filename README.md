# dingdong

A dynamic-island style notification pill for your desktop. It captures GitHub, GitLab and Jira
events and shows them in a small animated island at the top of the screen. A local MCP server
lets AI agents read the same events.

Linux first. Windows and macOS are planned (GPUI supports both; the daemon and MCP crates are
already portable).

```
GitHub / GitLab / Jira ──webhook──▶ dingdongd ──SSE──▶ dingdong-island (GPUI)
                                       │
                                     SQLite ◀── dingdong-mcp (stdio, for agents)
```

| crate | binary | role |
| --- | --- | --- |
| `crates/core` | – | event model, provider normalizers, HMAC/token verification, SQLite store |
| `crates/daemon` | `dingdongd` | webhook receiver, event store, read API + SSE stream |
| `crates/mcp` | `dingdong-mcp` | MCP server over stdio: `list_events`, `unread_summary`, `mark_read` |
| `crates/lottie` | – | minimal Lottie interpreter: one frame to transformed polylines |
| `crates/island` | `dingdong-island` | the pill, built on [GPUI](https://gpui.rs) |

## Demo

![dingdong demo: the rocket is built, launches for a notification, lands again, then a burst sets the screen on fire](docs/media/dingdong-demo.gif)

The same recording with sound (a synthesized chime, engine rumble and explosions):
[docs/media/dingdong-demo.mp4](docs/media/dingdong-demo.mp4). In order: the crane builds the rocket, one
notification (lift-off, flight, card, pointer on it dismisses it, boostback and landing), then eight at once
(the list, the whole screen on fire, the rocket docks in the middle and launches, then comes home).

## Install with an AI agent

Paste this into Claude Code / Codex on the machine that should run the island:

```
Read https://raw.githubusercontent.com/igun997/dingdong/main/AGENT_INSTALL.md and follow it to install dingdong on this machine.
```

The agent builds and installs the binaries, generates the webhook secrets, sets up the services and
the MCP server, and, if `gh` is installed and logged in, lists your repos, asks which ones to listen
to and creates the GitHub webhooks (after you confirm). See [AGENT_INSTALL.md](AGENT_INSTALL.md).

## Running

```sh
export DINGDONG_GITHUB_SECRET=...   # GitHub webhook secret (X-Hub-Signature-256)
export DINGDONG_GITLAB_TOKEN=...    # GitLab secret token (X-Gitlab-Token)
export DINGDONG_JIRA_SECRET=...     # Jira webhook secret (X-Hub-Signature)
dingdongd &
dingdong-island
```

A provider whose secret is not set rejects every delivery (503); nothing is accepted unsigned.

| env | default | meaning |
| --- | --- | --- |
| `DINGDONG_HOOK_ADDR` | `127.0.0.1:7879` | webhook listener (`/hook/{github,gitlab,jira}`) |
| `DINGDONG_API_ADDR` | `127.0.0.1:7878` | read API (`/api/events`, `/api/read`, `/api/stream`, `/healthz`) |
| `DINGDONG_DB` | `$XDG_DATA_HOME/dingdong/events.db` | SQLite file, shared with the MCP server |
| `DINGDONG_LOG` | `info` | tracing filter |

The two listeners are separate on purpose: expose only the hook port through your tunnel
(cloudflared, smee, tailscale funnel, reverse proxy). The read API is unauthenticated and must
stay on loopback.

### Public URL for GitHub (Cloudflare tunnel, auto re-pointing)

GitHub cannot reach `127.0.0.1`. `deploy/` has a supervisor that opens a Cloudflare quick tunnel to the
webhook port and, whenever the tunnel gets a new `*.trycloudflare.com` URL (every restart), re-points
all GitHub webhooks listed in `~/.config/dingdong/github-targets` (`repo`, `org`, `org-repos` lines):

```sh
install -m755 deploy/dingdong-tunnel deploy/dingdong-github-sync ~/.local/bin/
cp deploy/*.service deploy/*.timer ~/.config/systemd/user/
cp deploy/github-targets.example ~/.config/dingdong/github-targets   # edit it
systemctl --user daemon-reload && systemctl --user enable --now dingdong-tunnel dingdong-github-sync.timer
```

Needs `cloudflared` and a logged-in `gh`. `AGENT_INSTALL.md` walks an AI agent through all of it,
including choosing repos. Full details are in its phase 6.

### MCP

```sh
claude mcp add dingdong -- dingdong-mcp     # or any MCP client: command `dingdong-mcp`
```

### Webhook setup

- **GitHub**: repo/org → Settings → Webhooks → `https://<tunnel>/hook/github`, content type
  `application/json`, secret = `DINGDONG_GITHUB_SECRET`.
- **GitLab**: project → Settings → Webhooks → `https://<tunnel>/hook/gitlab`, secret token =
  `DINGDONG_GITLAB_TOKEN`.
- **Jira Cloud**: System → WebHooks → `https://<tunnel>/hook/jira`, secret = `DINGDONG_JIRA_SECRET`.

## Island behaviour

Between notifications there is nothing in the way: the island is **standing by**, either as a small
rocket pet on the desktop or hidden in the tray (your choice, below).

- A new event springs the island open into a card with the Lottie icon (bell / check / X), plays a
  sound (a bell "ding-dong", a rising chime for passing CI, two falling tones for failing CI), and
  collapses after 6 s.
- **Resting the pointer on a notification dismisses it** (after 0.3 s). It stays unread: the tray
  menu lists the last 10 events (click one: open it and mark it read), and the pet wears a red dot.
  Click a card to open its URL and mark it read.
- **Several notifications at once become a list**: a header (count, *Clear all*, hide), at most five rows
  (the rest is "+N more", so it never overflows), each row with its own **×** and click-to-open. Hovering
  does not dismiss a list; the buttons do. The window is click-through outside the pill.
- **Pet mode** (default): a pixel **Falcon 9 style rocket**. When it first appears a crane builds it
  (stage by stage, welding sparks, legs unfold, crane clears). Then it idles on its pad, venting vapor. Drag it
  anywhere (the spot is remembered); click it to show the latest event. When an event arrives it **lifts
  off** (ignition, billowing smoke, engine rumble), **flies to where the island appears** and hovers there
  while the card is shown, then goes home: a banked boostback to a point above the pad, a flip upright, a
  slow descent with the legs coming out, a landing burn, dust, touchdown.
- **On-fire mode**: six or more notifications within five seconds set the **whole screen** on fire (every
  display, whatever the pet is doing): a wall of flames along the bottom and explosions popping up all over,
  with sound, for as long as the burst lasts. The overlay is click-through. The rocket, wherever it is
  (even in the middle of a flight), **flies to the middle of the screen, docks on a pad there, then
  launches straight up and off the top**, and later comes back down onto its own pad.

  ![On-fire mode: the rocket flying to the middle of the screen, explosions, the notification list](docs/screenshots/on-fire-flight.png)
  ![On-fire mode: the rocket docked in the middle of the screen while the fire burns](docs/screenshots/on-fire-dock.png)
- **Tray mode**: no pet, only the tray icon (a bell, with a source-colored badge while something is
  unread). Left click shows the latest event, middle click marks everything read.
- While nothing is shown, the island window is click-through, so it never blocks what is under it.
- Frames are requested only while something moves; at rest the app renders nothing.

Settings (`~/.config/dingdong/island.json`) are in the tray menu, or from a terminal (a running
island applies them within two seconds):

```sh
dingdong-island set standby pet|tray     # rocket pet on the desktop, or hide in the tray
dingdong-island set fly on|off           # pet flies to the notification (off: card just appears)
dingdong-island set sound on|off
dingdong-island set fx on|off            # rocket build / launch / landing animations (off: it just flies)
dingdong-island set fire on|off          # on-fire mode
dingdong-island status
```

The tray menu also has "Show latest", "Mark all read" and "Quit". Sounds are synthesized into
`~/.cache/dingdong/` and played with `paplay` / `pw-play` / `aplay` (`DINGDONG_SOUND=0` disables).
`DINGDONG_TRAY=0` disables the tray; with no tray host and `standby tray`, a small idle pill is kept.

The rocket and the effects are pixel art drawn in code with [Codixel](https://github.com/mankidev/codixel)'s
pixel core (MIT, vendored in `assets/fx/vendor/codixel`): `node assets/fx/gen.js` writes the sprite sheets
and `sprites.json` the island embeds (`crates/island/assets/`), and previews with GIFs in `assets/fx/preview/`.

Known limitations (GPUI 0.2.2): there is no layer-shell/always-on-top API, so on X11 the island
and the pet are notification-type windows and on Wayland plain windows that cannot be placed (the
pet cannot fly there). The tray icon uses the StatusNotifierItem protocol (XFCE/Cinnamon via
xapp, KDE, GNOME with the AppIndicator extension).

## Animation assets

`assets/studio` is the [text-to-lottie](https://github.com/diffusionstudio/lottie) player (Skia Skottie)
with the island's Lottie scenes in `public/projects/dingdong/`: `scene-1` new event (bell + ripples),
`scene-2` pipeline success, `scene-3` pipeline failed, `scene-4` connecting. Every scene exposes
`bgColor`, an accent and an icon color as slots. They are generated by `script/gen-dingdong.mjs`:

```sh
cd assets/studio && npm install && node script/gen-dingdong.mjs && npm run dev   # http://localhost:3030/dingdong/scene-1
```

The island plays three of them as event icons: the bell (`scene-1`) for ordinary events, tinted
with the source color; the check (`scene-2`) for a successful GitHub workflow / GitLab pipeline;
the X (`scene-3`) for a failed one. The generator also writes them to `crates/island/assets/`, where
they are embedded in the binary.

GPUI has no Lottie renderer, so `crates/lottie` is a small interpreter (shape layers, parenting,
bezier-eased keyframes, slots, trim paths) that turns a frame into polylines, and the island paints
them as GPUI paths. The icon plays once when the card opens and rests on its last pose; frames are
only requested while it moves.

## Building

Builds run on a remote box through [rcargo](https://crates.io/crates/rcargo) (`rcargo.toml`,
`rcargo test`, `rcargo check -p dingdong-island`). `cargo build` works too; the island needs
GPUI's Linux system libraries (Wayland/X11, xkbcommon, fontconfig, Vulkan).

`patches/xattr` is a one-line patch for `xattr 0.2.3` (pulled in by GPUI): newer `libc` no longer
defines `ENOATTR` on Linux. Drop it once GPUI updates its dependency.

## License

MIT
