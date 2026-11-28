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
mkdir -p ~/.config/systemd/user ~/.config/autostart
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
cat > ~/.config/autostart/dingdong-island.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=dingdong island
Exec=%h/.local/bin/dingdong-island
X-GNOME-Autostart-enabled=true
EOF
sed -i "s|%h|$HOME|g" ~/.config/autostart/dingdong-island.desktop
systemctl --user daemon-reload && systemctl --user enable --now dingdongd
(setsid ~/.local/bin/dingdong-island >/dev/null 2>&1 &)   # start the island now
```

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

Ask which the user wants; recommend one that is already installed:

| option | how |
| --- | --- |
| Tailscale Funnel | `tailscale funnel --bg --set-path=/hook http://127.0.0.1:7879/hook` (exposes only `/hook`), URL `https://<host>.<tailnet>.ts.net/hook`. If the signed test below returns 404, the mount path is being stripped: adjust the target path |
| Cloudflare Tunnel | `cloudflared tunnel --url http://127.0.0.1:7879` (quick, URL changes) or a named tunnel with an ingress rule for path `/hook/.*` |
| Own server / reverse proxy | forward `https://host/hook/` to `127.0.0.1:7879` |

Never forward port 7878. Set `BASE` to the public base so the GitHub endpoint is `"$BASE/github"`
(for Tailscale above: `BASE=https://<host>.<tailnet>.ts.net/hook`; quick Cloudflare:
`BASE=https://<x>.trycloudflare.com/hook`). Verify it end to end by repeating the signed test from
phase 4 against `"$BASE/github"` and expecting `202`.

### 6b. Check access

```sh
gh auth status
gh api user --jq .login
```

Creating hooks needs the `repo` (or `admin:repo_hook`) scope; org-wide hooks need `admin:org_hook`.
If the scope is missing: `gh auth refresh -h github.com -s admin:repo_hook` (interactive, the user
must complete it).

### 6c. Choose which repos to listen to

Do **not** guess. List candidates, then let the user pick:

```sh
gh repo list --limit 200 --json nameWithOwner,isArchived,isFork,pushedAt,viewerPermission \
  --jq '.[] | select(.isArchived|not) | select(.viewerPermission=="ADMIN") | "\(.pushedAt[:10])  \(.nameWithOwner)\(if .isFork then " (fork)" else "" end)"'
# organizations:
gh api user/orgs --jq '.[].login'      # then: gh repo list <org> --limit 200 --json ...  (same filter)
```

Only repos where the user is ADMIN can take webhooks. Present the list newest-push-first, suggest
non-fork repos with recent pushes, and ask the user to choose: specific repos, "all of these", or an
org-wide hook (`orgs/<org>/hooks`, needs org owner). Wait for an explicit answer before creating anything.

Events to subscribe (what dingdong understands): `push`, `pull_request`, `pull_request_review`,
`pull_request_review_comment`, `issues`, `issue_comment`, `workflow_run`, `release`, `create`, `delete`.
Ask if the user wants fewer (busy repos: drop `push` and `issue_comment`).

### 6d. Create (idempotent) and record

For each chosen `OWNER/REPO`, reuse the hook if one already points at our URL, otherwise create it:

```sh
set -a; . ~/.config/dingdong/env; set +a
URL="$BASE/github"
for R in OWNER/REPO ...; do
  ID=$(gh api "repos/$R/hooks" --jq ".[] | select(.config.url==\"$URL\") | .id" | head -n1)
  ARGS=(-f name=web -f "config[url]=$URL" -f "config[content_type]=json" \
        -f "config[secret]=$DINGDONG_GITHUB_SECRET" -F active=true \
        -f 'events[]=push' -f 'events[]=pull_request' -f 'events[]=pull_request_review' \
        -f 'events[]=pull_request_review_comment' -f 'events[]=issues' -f 'events[]=issue_comment' \
        -f 'events[]=workflow_run' -f 'events[]=release' -f 'events[]=create' -f 'events[]=delete')
  if [ -n "$ID" ]; then gh api -X PATCH "repos/$R/hooks/$ID" "${ARGS[@]}" --silent && echo "updated $R #$ID"
  else ID=$(gh api -X POST "repos/$R/hooks" "${ARGS[@]}" --jq .id) && echo "created $R #$ID"; fi
  echo "$R $ID" >> ~/.config/dingdong/github-hooks.txt
done
```

Edit the `events[]` lines to match what the user chose. Org-wide: same call against `orgs/<org>/hooks`.
Report failures per repo (403 = no admin rights, 404 = wrong name) without aborting the others.

### 6e. Verify

```sh
gh api -X POST "repos/OWNER/REPO/hooks/ID/pings"      # GitHub sends a ping
sleep 3
gh api "repos/OWNER/REPO/hooks/ID/deliveries" --jq '.[0] | "\(.event) -> HTTP \(.status_code)"'
```

Expect `ping -> HTTP 204`: dingdong accepts and deliberately shows nothing for pings. `401` = secret
mismatch (re-run 6d so the hook gets the secret from `env`), `502/530` = tunnel down, `503` = secret
not set in the daemon's environment (restart: `systemctl --user restart dingdongd`).
Then ask the user to do one real thing (comment on an issue, push) and confirm the island shows it.

## 7. GitLab and Jira (offer, do not assume)

Ask whether they also want these. If yes, give the exact values; do not create anything without consent:

- GitLab: project -> Settings -> Webhooks -> URL `$BASE/gitlab`, Secret token = `DINGDONG_GITLAB_TOKEN`
  (read it locally with `grep GITLAB ~/.config/dingdong/env`), triggers: push, merge request, issues,
  comments, pipeline. With `glab` installed:
  `glab api -X POST projects/:id/hooks -f url="$BASE/gitlab" -f token="$DINGDONG_GITLAB_TOKEN" -F push_events=true -F merge_requests_events=true -F issues_events=true -F note_events=true -F pipeline_events=true`.
- Jira Cloud: System -> WebHooks -> URL `$BASE/jira`, secret = `DINGDONG_JIRA_SECRET`, events: issue
  created/updated/deleted, comment created/updated (manual; Jira has no safe CLI path).

## 8. Final report

Reply with a short checklist: binaries installed, services active, island seen (yes/no), MCP clients
registered, tunnel type + URL, the list of repos now being listened to (from
`~/.config/dingdong/github-hooks.txt`), and anything skipped or failed. Mention how to stop listening
to a repo: `gh api -X DELETE repos/OWNER/REPO/hooks/ID`, and how to update:
`git -C ~/.local/share/dingdong-src pull && cargo build --release ... && systemctl --user restart dingdongd`.
