<p align="center">
  <img src="assets/gray-logo.svg" alt="gray" width="96">
</p>
<h1 align="center">gray-essentials</h1>
<p align="center">Gray UX bundle: setup/migration, vim mode, themes, permissions, secrets, skills, and updates.</p>
<p align="center">
  <a href="https://github.com/vstaln/gray-qol/blob/main/LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <img alt="gray plugin" src="https://img.shields.io/badge/gray-plugin-7aa2f7.svg">
  <img alt="rust" src="https://img.shields.io/badge/built%20with-rust-orange.svg">
</p>

A Rust sidecar (lazy spawn, wire 1.1). It implements the plugin side of
`GRAY-QOL-CONTRACT.md` v2: everything that used to be a convenience hard-wired
into gray core now lives here, on top of the generic host API core exposes.

## What it does

- **Detector** (`session_start`, stat-only, well under 20 ms): looks at
  `~/.claude/`, `~/.claude.json`, `~/.codex/`, `~/.config/opencode/`,
  `~/.cursor/`, `~/.windsurf/`, `~/.config/devin/`, `~/.local/share/devin/`
  and `claude`, `codex`, `opencode`, `devin`, `cursor-agent`, `aider` on
  `PATH`. It never reads file contents. When it finds a tool it has not
  mentioned before, it shows one home row through `host/notice`. If several
  tools are new, they share one combined row.
- **`/essentials setup [tool]`**: a multi-select checklist, with a preview for each item:
  - rules (`CLAUDE.md` / `AGENTS.md`), appended to `~/.gray/AGENTS.md` as a
    marked section; the diff is shown first
  - skills, symlinked into `~/.gray/skills/`
  - MCP servers, merged into `~/.gray/mcp.json`; env, header and token
    values are masked in the preview
  - the matching subscription plugin, installed via `host/plugin_install`
  - `*_API_KEY` names found in the environment, with a pointer to `/connect`

  Every write is logged in `~/.gray/qol/state.json`. If you decline (an
  empty selection), the tool is never suggested again.
- **`/essentials undo [n]`**: reverts the last n imports.
- **`/essentials dismiss <tool>`**: stops notices for a tool. `/essentials setup <tool>` still works.
- **`/essentials scanned`**: lists every path the detector checked and what it found.
- **`/essentials first-run`**: the welcome screen, then setup for any detected tools,
  then a `connect_picker` outcome.
- **`/cd [path]`**: moves this chat to another folder. Gray restarts there
  with the chat open. Older versions of Gray copy a command to paste instead. Bare `/cd` means your home folder.
- **`/diff [path...]`**: uncommitted changes, staged and unstaged, with new files
  included, in a pager with one tab per file when they fit. Nothing is sent to the model.
- **`/fork [title]`**: copies this chat, images included, and switches to the
  copy. The original stays as it was.
- **`/worktree [name]`**: makes a git worktree on its own branch under
  `~/.gray/worktrees/`, copies this chat into it, and copies the command that
  opens it. `/worktree list` shows them; `/worktree rm <name>` removes one and
  keeps its branch, and git refuses if it has uncommitted changes.
- **`/copy [n | btw]`**: copies the last reply, the nth latest one, or the last
  `/btw` answer.
- **`/chats`**: your other open chats, grouped into needs input, working and
  done. Enter shows a chat's last reply and any prompt it is waiting on.
- **Keep awake**: the computer does not go to sleep on its own during a turn.
  Closing the lid still works as usual.
- **`/export [md | txt | file]`**: the current session's conversation (every
  message on the active branch, including what came before a compaction) for
  carrying the work into another agent harness. Bare `/export` asks: copy to clipboard or save to a file. `clip` copies markdown
  to the clipboard; `md` / `txt` write `./gray-<session>.md` / `.txt`; a path
  writes there (`.txt` is plain text, anything else markdown). Tool calls and
  results are kept but cut to about 2,000 characters each; thinking is left out.
- **`@` files and folders**: type `@` in the input box to filter and insert a
  path. Ignored files are left out, and images are attached.
- **Away recap** (`user_return`, 1 min away unless you change it): one sentence on what you were
  doing last, as a `Recap` card. Skipped when the transcript has not changed
  since the last one.
- **Prompt suggestions**: after a turn, the likely next message appears as
  ghost text in the composer; Enter on an empty line accepts it.
- **Automatic session titles**: the first answered turn names the session.
- **Issue links**: `#123` in a reply becomes a link to the repo's issue or PR
  (from `git remote get-url origin`).
- **Self-control**: the agent can change its own model and effort for the chat,
  shorten what it reads, undo its work and start again, and switch plugins on
  or off. Each switch asks you first, and it can't switch off anything that
  checks what it does. Turn it off with
  `gray plugin disable essentials/self-control`.
- **`/create <what it should do>`**: the agent writes a plugin for Gray, checks
  it, installs it and tries it, all in the same chat. It knows it can, so it can
  also offer one when Gray lacks a tool you need. The plugins are small Python
  scripts in `~/.gray/plugins-dev/`. Turn it off with
  `gray plugin disable essentials/create`.
- **Command titles**: `cat shot.png` shows as `Viewed shot.png`, `ls src` as
  `Listed src`, `rg foo` as `Searched foo`; anything else stays `Ran`.
- **Prompt templates**: `*.md` files in `.gray/prompts/` (project, up to the git
  root) and `~/.gray/prompts/` become slash commands, with YAML
  frontmatter (`description`, `argument-hint`) and `$ARGUMENTS`, `$1`,
  `${@:2}`, `${1:-default}` placeholders. The list is announced with
  `host/commands_changed`; the host has to re-read the plugin manifest to pick
  new templates up.
- **Records** (off by default): `gray plugin enable essentials/observe` keeps a
  log of every turn and tool call in `~/.gray/observe/`, read with `/observe`.
  `essentials/stamp` times them in `~/.gray/stamps/`, read with `/stamps`.
- **Auto-continue**: after a usage limit, the task resumes on its own when the
  limit resets.
- **Notify on finish** and **break reminder**: terminal notifications when a
  turn ends, and after a long working streak.
- **Session cleanup**: sessions idle past the configured period are deleted,
  at most once a day.
- **Interrupted hint**: a home row when this directory has interrupted
  sessions, cleared with `/essentials sessions dismiss`. Press `i` in the `/essentials`
  panel to hide it for good (or show it again); the choice is saved and
  running sessions follow it at their next turn.
- **`/settings` rows** for all of the above (away recap, suggestions, auto
  titles, issue links, session cleanup, auto-continue, notify on finish, keep awake, break
  reminder) — labels and defaults match what core used to ship.
- **`/essentials update`**: checks `gray update --check`, `gray plugin update --check
  all`, provider CLIs (npm / brew / pipx / uv / the tool's own updater) and
  `host/sessions`. It asks once through `host/ask`, then runs provider CLIs →
  `gray plugin update all` → `gray update` → `host/restart {resume}`, and
  prints a result for each item. Logs go to `~/.gray/qol/logs/`.

The plugin writes only under `$GRAY_HOME` (default `~/.gray`), and only
after you say yes.

## Secrets

A gray plugin that lets an agent use secrets without ever seeing them. The values live in the desktop keyring (libsecret, through `secret-tool`, with the attributes `service=gray-secrets name=NAME`) or, for the current session only, in the plugin's memory.

### How an agent gets a secret

The agent calls the `secret_request` tool with a name and a purpose. Gray shows a masked field inline in the terminal, and the user types the value there. The user alone can press Tab to tick "Save permanently", which stores the value in the keyring; otherwise the plugin keeps it in memory until the session ends. The value travels from gray's UI to the plugin process only, and the tool result the model sees is `{"name": ..., "status": "stored" | "session" | "declined"}`.

When there is no interactive terminal (print mode, gateway, Discord or Telegram sessions), the prompt is refused and the agent is told to ask the user to run `gray secrets set NAME` in a terminal. A value is never collected through a chat channel.

The prompt needs the `host.ask` capability: `gray plugin capabilities essentials --all`.

### Using a secret

The agent writes `{{secret:NAME}}` in a bash command. The plugin's tool/before hook rewrites the command so that it runs inside `gray-essentials exec --env NAME -- bash -c '...'`, with the placeholder replaced by `"${NAME}"`. The value is therefore never part of the command text, and it exists only in the child's environment. The wrapper replaces every value, its base64 form and its URL-encoded form with `<secret:NAME>` in the child's stdout and stderr, and it returns the child's exit code unchanged. The tool/after hook, which the manifest marks as required, masks the same values in all other tool output, and gray withholds the output if the hook fails.

Bash commands that call `secret-tool` or touch the plugin's own state are refused with an explanation.

Session values reach the wrapper over a 0600 unix socket in `$XDG_RUNTIME_DIR/gray-secrets/`, authorised by a random per-session token. A small reaper process removes the socket and the plugin's ledger when gray exits. If the plugin restarts mid-session, it no longer holds session values, so tool/after withholds output until they are requested again.

Values shorter than 6 characters are not masked, and the plugin warns about them.

### Keys that curl gets by itself

```
gray secrets host api.example.com EXAMPLE_TOKEN
gray secrets host internal.lan INTERNAL_KEY --header 'X-Api-Key: '
gray secrets host api.example.com --env EXAMPLE_TOKEN
```

After this the agent writes a plain `curl https://api.example.com/…` and the key goes with it, in the same way as a `{{secret:NAME}}`: never in the command text, and masked in the output. Without `--header` it is sent as `Authorization: Bearer …`. `--env` takes the key from a variable in the shell that started Gray, and is the only way on Windows, where there is no keyring. `gray secrets host` lists them, and `gray secrets host HOST --off` stops one.

A key only goes to exactly the host you wrote, with a port if only that port should match; `example.com` does not cover `api.example.com`. The call runs as written, without the key, when

- any address in it is another host, or has a login in it (`user@host`)
- an unquoted variable or wildcard could add an address; quote it: `curl "https://api.example.com/users/$ID"`
- an option can send it elsewhere (`--proxy`, `--connect-to`, `--resolve`, `--config`, `--next`, a `Host:` header) or isn't known here
- it follows redirects (`-L`) and the header isn't `Authorization` or `Cookie`, the two that curl drops when a redirect changes host
- the command sets a proxy variable or touches `.curlrc`
- it already sets that header, or the shell wouldn't run it: a heredoc body, a comment or quoted text

A proxy already set in your own environment or `~/.curlrc` still applies. This was the Latchkey plugin. Its hosts in `~/.gray/latchkey/config.json` keep working here, and are copied to `~/.gray/secrets/hosts.json` the first time you change one. While Latchkey itself is installed and on, it does this instead.

### Command line

```
gray secrets set NAME                                     store a secret (typed without echo)
gray secrets rm NAME                                      delete a stored secret
gray secrets list                                         names, lifetime, created, last used
gray secrets host HOST NAME                               send a secret to HOST with curl by itself
gray secrets exec --env NAME[,NAME] [--file NAME] -- CMD  run CMD with secrets injected, output masked
gray secrets elevate-setup                                print the lines that enable gray-askpass
```

`--file NAME` writes the value to a 0600 file inside a 0700 directory under `$XDG_RUNTIME_DIR`, passes its path to the child as `NAME_FILE`, and deletes it on exit.

### Audit log

`~/.gray/secrets/audit.log` is append-only and records the time, session id, secret name, action (`set`, `use`, `deny`, `rm`, `request`) and the first 80 characters of the command with values masked. It never records values. Metadata for permanent secrets (created, last used) is kept in `~/.gray/secrets/index.json`.

### Elevation

`gray-askpass` is a sudo askpass helper. It reads the requesting command from its parent sudo process and the gray session id, shows both in a `/usr/bin/gnome-ssh-askpass` dialog, and appends an approved or cancelled line to the audit log. It never logs the password. `gray secrets elevate-setup` prints the lines to add to `~/.config/bspwm/bspwmrc` and `/etc/sudo.conf`; it does not change any file itself.

## Skills

Discovers agent skills across `~/.gray/skills`, `~/.claude/skills`, `~/.config/opencode`, `~/.agents/skills`, and project skill directories, adds one prompt line telling the model to load a skill only when you ask for it, and exposes:

- **`/skills [name|verb]`**: list installed skills, run a skill directly (`/skills <name> [args]`), toggle (`on`/`off`/`enable`/`disable`), `search`, `install`, or `remove`. Publishes dynamic per-command completions to `~/.gray/plugins/essentials-completion.json`.
- **`skill` tool**: lets the model load a skill's instructions on demand (expanding `${SKILL_DIR}` and `$ARGUMENTS`).
- **`skills_search` / `skills_install` tools**: search npm (`keywords:agent-skills`), GitHub (`topic:agent-skills` / `SKILL.md`), and the `skills` CLI, and install verified `SKILL.md` packs into `~/.gray/skills/<name>/`.

## Install

```sh
cargo build --release
gray plugin install ./target/release/gray-essentials
```

## Development

```sh
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

---
Part of the [gray](https://github.com/vstaln/gray) plugin ecosystem —
the open-source AI agent harness. <https://gray.alignment.id>
