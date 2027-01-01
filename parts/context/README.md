<div align="center">
  <img alt="gray-context" src="assets/icon.svg" width="120" height="120" />
  <h1>gray-context</h1>
  <p><strong>One sidecar for the context window: keep it in budget, then fill it with the right text.</strong></p>
  <p>
    <a href="https://gray.alignment.id">Website</a> ·
    <a href="https://github.com/vstaln/gray-context">Source</a> ·
    <a href="https://github.com/vstaln/gray">gray</a>
  </p>
  <p>
    <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-1c1c20?style=flat-square&labelColor=0a0a0b" /></a>
    <a href="https://www.rust-lang.org"><img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-rust-1c1c20?style=flat-square&labelColor=0a0a0b&logo=rust&logoColor=d4a373" /></a>
    <img alt="gray plugin" src="https://img.shields.io/badge/gray-plugin-1c1c20?style=flat-square&labelColor=0a0a0b&color=7aa2f7" />
  </p>
</div>

<br/>

```bash
gray plugin install context
```

Small things worth having in the prompt, and what the prompt costs. Each part
keeps its own `~/.gray/<part>/` state and can be turned off on its own, for
example `gray plugin disable context/gh-issues`.

| Part | What it does | Commands |
|---|---|---|
| `context-pin` | Puts a file or a note in every turn of a chat | `/pin` `/unpin` `/pins` |
| `include` | Expands `@path` lines in `AGENTS.md` | `/include` |
| `dirty-guard` | Says at the start of a turn when the work tree has changes | `/dirty` |
| `gh-issues` | Adds the title when you write `#12` | `/ghissues` |
| `cacheopt` | Prompt-cache hit rate | `/cachestats` |

## Moving from the older parts

> Part of Gray essentials. Switch it on or off with `gray plugin parts essentials`.

Version 0.3 dropped five parts, because Gray does their work itself now or has
a better place for it. Their files in `~/.gray/` are left alone.

| Part | Use this instead |
|---|---|
| `compact` | Gray summarizes long chats itself. `/compact` is Gray's own command. |
| `truncate` | Gray saves long output to a file and shows the start and end. |
| `rules` | Gray reads `AGENTS.md` and `CLAUDE.md` itself. |
| `header` | Move the text of `~/.gray/header.txt` into `~/.gray/AGENTS.md`. |
| `resources` | `/pin <file>` for one chat, or an `@path` line in `AGENTS.md` for all of them. |

