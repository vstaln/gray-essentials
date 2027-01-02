# gray-tasks

> Part of Gray essentials. Switch it on or off with `gray plugin parts essentials`.

Todos, goals and monitors, each a **part** that can be switched on or off on its
own. All are off until you turn them on.

| Part | Was | Tools | Commands | State |
|---|---|---|---|---|
| `todo` | `gray-todo` | `todo` | `/todos` | `~/.gray/todos/` |
| `goal` | `gray-goal` | `goal` | `/goal` | `~/.gray/goals/` |
| `monitor` | | `monitor` | `/monitor` | none; monitors end with the session |

`/tasks` lists them.

## Turning parts on and off

Parts are toggled through gray core, which is the only writer of the state file
`$GRAY_HOME/plugins/parts.json` (overrides only):

```sh
gray plugin parts essentials
gray plugin enable essentials/goal
gray plugin disable essentials/goal
```

A disabled part contributes nothing to the manifest — no tools, no slash
commands, no completion words, no hooks — receives no events, and a tool or
command naming one of its tools answers the normal unknown-tool or
unknown-command error. Enabled parts keep the names, state directories and
behaviour they had as standalone plugins.

## What is gone

`/loop`, `/gsd`, `/workflow`, `/workflows`, `/deep-research`, `/plan`,
`/plan-review` and `/plan-accept` were removed. A loop that was running does not
go on. Nothing is deleted: loops stay in `~/.gray/loop/`, plan mode in
`~/.gray/plan/`, and the rest in the project, in `.gsd/`, `.gray/workflows/` and
`.gray/plans/`.

## Kanban boards

The `/kanban` board is gone since 0.4.0. `/todos` keeps the same kind of list,
with the same agent able to change it. Nothing is deleted: old boards stay as
JSON files, one per board, in `~/.gray/kanban/`. To move one over, ask the
agent: "read my board in ~/.gray/kanban and add the open cards to my todos".

## CLI

`gray-tasks <part> <args…>` runs that part's former CLI. Bare `gray tasks` on a
terminal lists the parts and their state.

```sh
gray tasks goal list
gray tasks manifest          # the merged manifest, enabled parts only
```

`todo` and `monitor` have no CLI of their own; their tools and slash commands
are the whole surface.

## Hooks

Hook results are merged the way the merged plugins always did: text fields from
every enabled owner are joined with a blank line.

| Hook | Parts |
|---|---|
| `prompt/context` | goal |
| `agent/before_start` | goal, monitor |
| `event/notify` | goal (`turn_end`) |

## Layout

`src/lib.rs` is the shared dispatcher: it reads the parts state once at start,
builds the manifest from the enabled parts, and routes `tool/call`,
`command/run`, the hooks and the part CLIs. `src/parts.rs` owns the on/off
contract. Each part's source lives under `src/mods/`, nearly verbatim from its
standalone repo, with only the entry points renamed (`manifest_<part>`,
`handle_<part>`).

## Development

```sh
cargo fmt
cargo build --release
gray plugin check .          # conformance probe: the plugin-dev plugin
```

The tests are the ported ones from each part; `todo` touches
`GRAY_HOME`, so `RUST_TEST_THREADS=1` in `.cargo/config.toml` keeps them serial.
