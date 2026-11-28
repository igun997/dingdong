# dingdong — agent install prompt

> **For the human:** paste this to your AI agent (Claude Code, Codex, ...) in a terminal on the
> machine where the island should run:
>
> `Read https://raw.githubusercontent.com/igun997/dingdong/main/AGENT_INSTALL.md and follow it to install dingdong on this machine.`
>
> or paste the whole file. Answer the agent's questions; it does the rest.

---

You are installing **dingdong** on this machine: a local daemon that receives GitHub / GitLab / Jira
webhooks, a dynamic-island style notification pill, and a local MCP server. Repo:
`https://github.com/igun997/dingdong`. Reply in the user's language.

## Ground rules

- Work step by step. After each phase, run its **Verify** command and show the result in one line.
- Ask before: opening a public tunnel, creating/changing any webhook on GitHub, writing outside
  `~/.config/dingdong`, `~/.local`, `~/.config/systemd/user`, `~/.config/autostart`.
- **Secrets**: generate them locally, store them only in `~/.config/dingdong/env` (mode 600) and send
  them only to the provider they belong to. Never print them in chat, logs or commits.
- The read API (`127.0.0.1:7878`) has **no authentication**. Never expose it; only the webhook
  port (`127.0.0.1:7879`, paths `/hook/*`) may be tunneled.
- If a step fails, diagnose and fix the root cause once; if still blocked, stop and report exactly
  what failed. Do not skip verification.
- Linux is supported today (X11 fully; Wayland works but cannot pin the island to the top).
  On macOS/Windows install only `dingdongd` + `dingdong-mcp` and tell the user the island is not ready.

## 1. Preflight

```sh
uname -sm; echo "session=$XDG_SESSION_TYPE"
command -v git cargo rustc gh openssl systemctl cloudflared tailscale claude codex 2>&1
```

- Missing `git`/`openssl`: install with the system package manager (ask first).
- Missing Rust: install via `rustup` (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y`). Need a recent stable toolchain (edition 2024; the project is built with 1.96).
- Linux build needs a C compiler plus the X11/xkbcommon link libraries. On Debian/Ubuntu:
  `sudo apt-get install -y build-essential pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev`
  (dnf: `gcc libxcb-devel libxkbcommon-devel libxkbcommon-x11-devel`; pacman: `base-devel libxcb libxkbcommon libxkbcommon-x11`).
  Ask before running sudo. At runtime GPUI also loads Vulkan/Mesa and fontconfig, which any desktop
  has; if the island fails to start, read its stderr for the missing library.
- Tell the user which of these you found and what you will install.

## 2. Build and install

```sh
mkdir -p ~/.local/share/dingdong-src ~/.local/bin
git clone https://github.com/igun997/dingdong ~/.local/share/dingdong-src 2>/dev/null || git -C ~/.local/share/dingdong-src pull --ff-only
cd ~/.local/share/dingdong-src
cargo build --release -p dingdongd -p dingdong-mcp -p dingdong-island   # island only on Linux desktops: drop it elsewhere
for b in dingdongd dingdong-mcp dingdong-island; do [ -f target/release/$b ] && install -m755 target/release/$b ~/.local/bin/; done
# helper scripts for the GitHub tunnel (phase 6) live in ./deploy
```

Build clone-and-build, not `cargo install --git`: the workspace carries a `[patch]` for `xattr`
that `cargo install` may ignore. The first build takes several minutes (GPUI).
If this machine is slow, `rcargo` (if installed) can build remotely: `rcargo --pull build --release ...`.

**Verify:** `ls -l ~/.local/bin/dingdong*` lists the binaries with the executable bit. Do **not** run
`dingdongd` to check it: it has no `--help` and would start and bind the ports.

## 3. Configure secrets

```sh
mkdir -p ~/.config/dingdong && chmod 700 ~/.config/dingdong
[ -f ~/.config/dingdong/env ] || {
  umask 077
  cat > ~/.config/dingdong/env <<EOF
DINGDONG_GITHUB_SECRET=$(openssl rand -hex 32)
DINGDONG_GITLAB_TOKEN=$(openssl rand -hex 32)
DINGDONG_JIRA_SECRET=$(openssl rand -hex 32)
EOF
}
chmod 600 ~/.config/dingdong/env
```

Do not overwrite an existing file (the secrets are already registered with providers).

## 4. Run as services (Linux, systemd user)

```sh
mkdir -p ~/.config/systemd/user
cat > ~/.config/systemd/user/dingdongd.service <<'EOF'
[Unit]
Description=dingdong daemon (webhooks -> events)
After=network-online.target

[Service]
EnvironmentFile=%h/.config/dingdong/env
ExecStart=%h/.local/bin/dingdongd
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
EOF
# the island: a user service tied to the graphical session, restarted if it ever crashes
cp ~/.local/share/dingdong-src/deploy/dingdong-island.service ~/.config/systemd/user/   # or the deploy/ folder of the release archive
rm -f ~/.config/autostart/dingdong-island.desktop      # an older install used this; two copies would fight
systemctl --user daemon-reload && systemctl --user enable --now dingdongd dingdong-island
```

If the island ever dies, the journal has the reason (it logs a backtrace):
`journalctl --user -u dingdong-island -n 50`. Without a systemd user session, fall back to
`(setsid ~/.local/bin/dingdong-island >/dev/null 2>&1 &)` and an autostart entry of the desktop's own.

Without systemd: run `set -a; . ~/.config/dingdong/env; set +a; dingdongd &` and tell the user it will not survive reboot.

**Verify:** `curl -fsS http://127.0.0.1:7878/healthz` prints `ok`, and
`systemctl --user is-active dingdongd` prints `active`. Then an end-to-end local test (signed, so it
proves the secret is wired):

```sh
set -a; . ~/.config/dingdong/env; set +a
B='{"ref":"refs/heads/main","commits":[{}],"head_commit":{"message":"dingdong install test"},"sender":{"login":"installer"},"repository":{"full_name":"local/test"}}'
S=$(printf %s "$B" | openssl dgst -sha256 -hmac "$DINGDONG_GITHUB_SECRET" | sed 's/^.* //')
curl -s -o /dev/null -w '%{http_code}\n' -H 'X-GitHub-Event: push' -H "X-Hub-Signature-256: sha256=$S" -d "$B" http://127.0.0.1:7879/hook/github   # expect 202
```

The island pill should appear at the top-center of the screen and expand. Ask the user to confirm
they see it. Then clear the test event: `curl -s -X POST http://127.0.0.1:7878/api/read`.

**Island options (ask once, then apply):** between notifications the island either shows a small rocket pet on
the desktop or hides in the tray. Ask which the user prefers (default: pet) and whether the pet should fly to
where notifications appear. Apply with `dingdong-island set standby pet|tray`, `dingdong-island set fly on|off`,
`dingdong-island set sound on|off`, `dingdong-island set fx on|off` (the rocket's build / launch / landing animations) and
`dingdong-island set fire on|off` (on-fire mode: a burst of notifications sets the whole screen ablaze with explosions) (`dingdong-island status` shows them; a running island applies changes within
two seconds). Tell the user: resting the pointer on a notification dismisses it (it stays unread in the tray menu),
the pet can be dragged anywhere, and the same switches are in the tray menu. On Wayland the pet cannot fly.

## 5. MCP server for agents

Register `dingdong-mcp` (stdio) with the agent CLIs that exist here, asking first:

```sh
command -v claude >/dev/null && claude mcp add dingdong -- ~/.local/bin/dingdong-mcp
command -v codex  >/dev/null && codex  mcp add dingdong -- ~/.local/bin/dingdong-mcp
```

Tools: `list_events`, `unread_summary`, `mark_read`. It reads the same SQLite file as the daemon.

## 6. GitHub webhooks (only if `gh` is installed and authenticated)

Skip this phase if `gh` is missing: tell the user to install it (`https://cli.github.com`) or add the
webhooks by hand (Settings -> Webhooks, content type `application/json`, the secret from
`DINGDONG_GITHUB_SECRET`, events below). Do not try to install `gh` yourself without asking.

### 6a. Public URL (GitHub must reach port 7879)

GitHub cannot reach `127.0.0.1`. Ask which the user wants and say plainly what each costs:

| option | how | URL stability |
| --- | --- | --- |
| **Cloudflare quick tunnel** (no account, no domain) | `deploy/dingdong-tunnel` below | new random `*.trycloudflare.com` every time cloudflared restarts; **the scripts re-point the GitHub webhooks automatically** |
| Cloudflare named tunnel | needs a Cloudflare account + a domain/hostname; `cloudflared tunnel create` + ingress rule for path `/hook/.*` | stable, nothing to re-point: `dingdong-github-sync https://hooks.example.com` once |
| Tailscale Funnel | `tailscale funnel --bg --set-path=/hook http://127.0.0.1:7879/hook` (only if the tailnet allows Funnel) | stable `https://<host>.<tailnet>.ts.net` |
| Own server / reverse proxy | forward `https://host/hook/` to `127.0.0.1:7879` | stable |

Never forward port 7878 (unauthenticated API). Only `/hook/*` may be public.

**Quick tunnel with auto re-pointing (the default we ship).** `deploy/` contains:

- `dingdong-tunnel`: runs `cloudflared tunnel --url http://127.0.0.1:7879`, and each time it prints a
  new URL it runs `dingdong-github-sync <url>`, then stores the URL in `~/.config/dingdong/tunnel-url`.
- `dingdong-github-sync [url]`: makes every webhook listed in `~/.config/dingdong/github-targets`
  point at `<url>/hook/github` with the right secret and events. Idempotent: creates missing hooks,
  updates changed ones, skips correct ones, removes duplicates of *our* hook (URL ends in
  `/hook/github`) and never touches other webhooks. Retries when GitHub throttles bursts of writes.
- units: `dingdong-tunnel.service` (Restart=always, so a dropped or crashed tunnel comes back with a
  fresh URL and the hooks follow), `dingdong-github-sync.service` + `.timer` (hourly check, picks
  up new repos for `org-repos` targets).

Install (ask first; no sudo needed):

```sh
SRC=~/.local/share/dingdong-src/deploy     # or the deploy/ folder of the release archive
arch=$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/')
command -v cloudflared >/dev/null || { curl -fsSL -o ~/.local/bin/cloudflared \
  "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-$arch" && chmod +x ~/.local/bin/cloudflared; }
install -m755 $SRC/dingdong-tunnel $SRC/dingdong-github-sync ~/.local/bin/
cp $SRC/dingdong-tunnel.service $SRC/dingdong-github-sync.service $SRC/dingdong-github-sync.timer ~/.config/systemd/user/
systemctl --user daemon-reload
```

Do **not** start the tunnel yet: it publishes the daemon to the internet and, once targets exist, writes
webhooks. First do 6b and 6c.

### 6b. Check access

```sh
gh auth status
gh api user --jq .login
```

`repo` scope is enough for `repo` and `org-repos` targets. An `org` target (ONE webhook for a whole
organization, covering future repos too) needs org owner **and** the `admin:org_hook` scope:
`gh auth refresh -h github.com -s admin:org_hook` (interactive: it prints a one-time code that the user
enters at https://github.com/login/device; relay the code, wait for them). Without that scope the API
answers `404 Not Found` for `orgs/<org>/hooks`, which looks like a wrong name but is the missing scope.

### 6c. Choose which repos to listen to

Do **not** guess. List candidates, then let the user pick:

```sh
gh repo list --limit 200 --json nameWithOwner,isArchived,isFork,pushedAt,viewerPermission \
  --jq '.[] | select(.isArchived|not) | select(.viewerPermission=="ADMIN") | "\(.pushedAt[:10])  \(.nameWithOwner)\(if .isFork then " (fork)" else "" end)"'
gh api user/orgs --paginate --jq '.[].login'      # organizations (30 per page: always --paginate)
# how many repos an org would add:
gh repo list <org> --limit 1000 --json isArchived,viewerPermission --jq '[.[]|select(.isArchived|not)|select(.viewerPermission=="ADMIN")]|length'
```

Only repos where the user is ADMIN can take webhooks. Present the list newest-push-first, suggest
non-fork repos with recent pushes. If the user names an org loosely ("cds"), match it against the org
list and confirm the exact login. **Warn about size**: `org-repos` creates one hook per repo (an org
with 200+ repos means 200+ hooks, all re-patched whenever a quick tunnel gets a new URL); one `org`
target is far lighter if the scope can be had. Wait for an explicit answer before creating anything.

Write the answer to `~/.config/dingdong/github-targets` (format in `deploy/github-targets.example`):

```
repo      owner/name
org       name          # one org webhook (needs admin:org_hook)
org-repos name          # a hook on every repo you administer in the org
```

Events subscribed by default: `push`, `pull_request`, `pull_request_review`,
`pull_request_review_comment`, `issues`, `issue_comment`, `workflow_run`, `release`, `create`, `delete`.
For fewer, set `DINGDONG_GITHUB_EVENTS="pull_request issues workflow_run release"` in the service
environment (and `FORCE=1 dingdong-github-sync` once to re-send).

### 6d. Start it

```sh
systemctl --user enable --now dingdong-tunnel dingdong-github-sync.timer
for i in $(seq 1 45); do [ -s ~/.config/dingdong/tunnel-url ] && break; sleep 2; done
cat ~/.config/dingdong/tunnel-url
journalctl --user -u dingdong-tunnel -n 400 --no-pager | grep -E '^.*(new|set|same|FAIL|target URL)'
```

The last line printed by the sync is `target URL: ...  changed: N  failed: M`. Report every `FAIL`
line (403 = no admin rights on that repo, 404 on an org = missing `admin:org_hook` scope, otherwise
the GitHub message). `gh` must be able to reach its token from a systemd user service: the keyring
works when the session's D-Bus is available (it was on a normal desktop login); if sync fails with an
auth error, run `dingdong-github-sync` once by hand to see it, and tell the user.

The first run on a big org takes minutes (writes are throttled on purpose); don't treat it as hung.

### 6e. Verify

```sh
R=OWNER/REPO
ID=$(gh api repos/$R/hooks --jq '.[] | select(.config.url|test("/hook/github$")) | .id')
gh api -X POST repos/$R/hooks/$ID/pings --silent; sleep 3
gh api repos/$R/hooks/$ID/deliveries --jq '.[0] | "\(.event) -> HTTP \(.status_code)"'
```

Expect `ping -> HTTP 204`: dingdong accepts and deliberately shows nothing for pings. `401` = secret
mismatch (`FORCE=1 dingdong-github-sync`), `502/530` = tunnel down (`systemctl --user status
dingdong-tunnel`), `503` = secret not set in the daemon's environment (restart `dingdongd`).
Check the auto re-point once: `systemctl --user restart dingdong-tunnel`, wait for
`~/.config/dingdong/tunnel-url` to reappear, and confirm the hook URL changed to it.
Then ask the user to do one real thing (comment on an issue, push) and confirm the island shows it.

**Stop listening:** remove the line from `github-targets`, then delete the hook:
`gh api -X DELETE repos/OWNER/REPO/hooks/ID`. To stop everything: `systemctl --user disable --now dingdong-tunnel dingdong-github-sync.timer`
(the hooks keep pointing at a dead URL and GitHub shows failed deliveries until they are deleted).

## 7. GitLab and Jira (offer, do not assume)

Ask whether they also want these. If yes, give the exact values; do not create anything without consent.
`$BASE` is the public base (`cat ~/.config/dingdong/tunnel-url`, no `/hook`) with `/hook` appended below. These two are
**not** re-pointed automatically: with a quick tunnel their URL goes stale on every restart, so recommend a stable
hostname (named tunnel / Tailscale Funnel / own server) before wiring GitLab or Jira.

- GitLab: project -> Settings -> Webhooks -> URL `$BASE/hook/gitlab`, Secret token = `DINGDONG_GITLAB_TOKEN`
  (read it locally with `grep GITLAB ~/.config/dingdong/env`), triggers: push, merge request, issues,
  comments, pipeline. With `glab` installed:
  `glab api -X POST projects/:id/hooks -f url="$BASE/hook/gitlab" -f token="$DINGDONG_GITLAB_TOKEN" -F push_events=true -F merge_requests_events=true -F issues_events=true -F note_events=true -F pipeline_events=true`.
- Jira Cloud: System -> WebHooks -> URL `$BASE/hook/jira`, secret = `DINGDONG_JIRA_SECRET`, events: issue
  created/updated/deleted, comment created/updated (manual; Jira has no safe CLI path).

## 8. Final report

Reply with a short checklist: binaries installed, services active, island seen (yes/no), MCP clients
registered, tunnel type + URL, the list of repos now being listened to (from
`~/.config/dingdong/github-hooks.txt`), and anything skipped or failed. Mention how to stop listening
to a repo: `gh api -X DELETE repos/OWNER/REPO/hooks/ID`, and how to update:
`git -C ~/.local/share/dingdong-src pull && cargo build --release ... && systemctl --user restart dingdongd`.
