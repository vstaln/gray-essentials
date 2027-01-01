<div align="center">
  <img alt="gray-prompt" src="assets/icon.svg" width="120" height="120" />
  <h1>gray-prompt</h1>
  <p><strong>Layered prompt customization, plus the input shaping that feeds it.</strong></p>
  <p>
    <a href="https://gray.alignment.id">Website</a> ·
    <a href="https://gray.alignment.id/plugins/gray-prompt">Store</a> ·
    <a href="https://github.com/vstaln/gray-prompt">Source</a> ·
    <a href="https://github.com/vstaln/gray">gray</a>
  </p>
  <p>
    <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-1c1c20?style=flat-square&labelColor=0a0a0b" /></a>
    <a href="https://www.rust-lang.org"><img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-rust-1c1c20?style=flat-square&labelColor=0a0a0b&logo=rust&logoColor=d4a373" /></a>
    <a href="https://gray.alignment.id/plugins/gray-prompt"><img alt="gray plugin" src="https://img.shields.io/badge/gray-plugin-1c1c20?style=flat-square&labelColor=0a0a0b&color=7aa2f7" /></a>
  </p>
</div>

<br/>

```bash
gray plugin install prompt
```

Two parts, each switched on or off on its own:

| Part | On by default | What it does | Command | Files |
|---|---|---|---|---|
| `custom` | yes | Adds your prompt files to every session | `/prompt` | `~/.gray/prompt/custom.md`, `<cwd>/.gray-prompt.md` |
| `snippets` | no | Saved text you drop into a message with `@name` | `/snip` | `~/.gray/snippets/snippets.json` |

## The `custom` part

> Part of Gray essentials. Switch it on or off with `gray plugin parts essentials`.

On `prompt/context`, every customization file that exists is injected, in
order:

1. `~/.gray/prompt/custom.md` — global, applies to every session
   (`$GRAY_HOME` honored, `$HOME/.gray` fallback)
2. `<session.cwd>/.gray-prompt.md` — per-project

Each file is capped at 8 KiB. When nothing is found, the hook returns `{}`
and injects nothing. `/prompt` lists what the last `prompt/context` call
actually injected: source paths and byte sizes.

## The `snippets` part

`/snip save py use python3, not python` saves a snippet, and `@py` in any later
message becomes that text. `/snip list`, `/snip show <name>` and `/snip del
<name>` do the rest, and `@@` writes a plain `@`.

This was the `snippets` plugin. Anyone who had it keeps it: updating moves them
here with that part on, and their saved snippets stay where they are.

## Turning parts on and off

```sh
gray plugin parts prompt             # what is on
gray plugin enable prompt/snippets
gray plugin disable prompt/custom
```

## Moving from the older parts

Version 0.4 dropped four parts that were off by default. Their files are left
where they are.

- **`commands` (`/cmd`) and `preset` (`/preset`):** Gray reads
  `~/.gray/prompts/*.md` itself now, and each file is a command of its own.
  `mkdir -p ~/.gray/prompts && mv ~/.gray/commands/*.md ~/.gray/presets/*.md
  ~/.gray/prompts/` turns `/cmd review` into `/review`.
- **`transform` (`/transform`):** use a snippet for text you reuse. Rules that
  rewrote words on their own have no replacement.
- **`inline-bash` (`/inline`):** no replacement. Ask the agent to run it.

## Develop

```sh
cargo fmt
cargo build --release
gray account check      # entry point + manifest handshake
gray account publish    # check → build → release → publish to the gray registry
```

Bump `version` in `Cargo.toml` before each `publish`; the registry refuses to
republish a version.

## Tags

`gray` `plugin` `prompt` `snippets` `rust`

---
Part of the [gray](https://github.com/vstaln/gray) plugin ecosystem —
the open-source AI agent harness. <https://gray.alignment.id>
