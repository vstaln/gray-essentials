# Changelog

## [Unreleased]

### Added
- **`/swarm <job>` gives a job to a team.** The chat splits it into tasks, shows you the split, and starts the agents. When they are done, a new agent that built none of it tries the result, and what it finds goes back to the team.
- **Idle subagents are woken for the next task.** One that finds nothing ready ends its turn, and goes on when a task it can do is free. One that stops with a task unfinished is reminded once, and then the task goes to someone else.
- **Write to all subagents of a chat at once.** `subagent_message` with the name `team` reaches everyone at work, from the chat or from one of them, and those that start later read it too. Each subagent can send 30 messages, and one to everyone counts as 5, so that they work more than they talk.
- **Subagents can split a job from one task list.** The chat adds tasks and says which come after which; each subagent takes one, and finishing it hands over the next with the results it builds on. If a subagent stops halfway, its task is free again.
- **Subagents are part of essentials.** `/subagents`, `gray subagents`, `gray narrow`, the agent tools, your settings and your past runs work as before. The separate `subagents` plugin is no longer needed; while it is installed, this part waits. Turn it off with `gray plugin disable essentials/subagents`.
- **The `stats` plugin is part of essentials.** `/observe` shows a log of turns and tool calls, and `/stamps` shows how long they took. Both are off until you run `gray plugin enable essentials/observe` or `essentials/stamp`; if you had `stats`, updating turns them on for you. Its `/usage` and `/tokens` are `/cost` here, with the same numbers from the same files. Both records stayed empty in the old plugin, because it never asked Gray for the events; here they fill up.

## [0.8.0] - 2027-01-02

### Added
- **The model can clear old command output from its own context.** It writes down what it still needs, and the rest is no longer sent to it, though it can read any of it back. A line under a command's output tells it when there is a lot to clear. This is off unless you turn it on with `gray plugin enable essentials/self-memory`. It does nothing on Claude models, which lose their earlier thinking when older messages change. Needs the Gray release after 0.3.0.

## [0.7.0] - 2026-12-27

### Added
- **"Be ambitious about the outcome, conservative about complexity." now comes from here, not from Gray's own prompt.** It is sent only when essentials is installed with `--global`. Turn it off with `gray plugin disable essentials/ambition`.
- **The model is told where to read how Gray can be changed.** Ask for a color, a layout or a hidden button and it reads `gray --dump-customization` first, which needs a Gray that has that option. Turn it off with `gray plugin disable essentials/customize`.
- **One sentence asks the model to check its work before it finishes.** It is sent only when essentials is installed with `--global`, and you can turn it off with `gray plugin disable essentials/check-work`.
- **Type `@` to pick a file or folder.** The list filters as you type and skips whatever `.gitignore` skips. Enter or Tab puts the path in your message, and an image, PDF, video or audio file is attached instead. Turn it off with the `mention` part. Needs gray 0.3.0 or later.
- **Shell commands get a readable title.** `cat shot.png` shows as `Viewed shot.png`, `ls src` as `Listed src`, `rg foo` as `Searched foo`. Anything with several steps still says `Ran`. Turn it off with the `command-titles` part. Needs gray 0.3.0 or later.

- **See your changes with `/diff`.** It shows staged and unstaged edits plus new files, without using a model turn. Add a path to narrow it.
- **Branch a chat with `/fork`.** You move to a copy and the original stays as it was.
- **Work in parallel with `/worktree`.** It makes a git worktree on its own branch, copies the chat into it, and gives you the command to open it.
- **See which chats need you with `/chats`.** It lists your other open chats as needs input, working or done, and Enter shows what one last said.
- **Copy an older reply with `/copy 2`.** 1 is the latest, 2 the one before it.
- **The computer stays awake during a turn.** It no longer sleeps on its own while Gray is working. Turn it off with "Keep awake" in `/essentials`.

### Fixed
- **Commands stop suggesting arguments that are not theirs.** Typing `/cd ` or `/cost ` offered the `/essentials` subcommands, such as `undo`, and Enter could fill one in.

### Changed
- **`/cd` moves the chat itself.** Gray restarts in the new folder with the chat open, and the chat is listed there from then on. It needs gray 0.3.0; older versions still copy a command to paste.
- **A chat stopped by a usage limit continues as soon as any account is free.** Before, it slept until the first account's reset time, even after you picked another account.
- **`/continue` stays in the same chat.** It clears what the model is sent and starts again from the short note, instead of opening another chat. Continuing a different chat by id, and older gray versions, still open a new one.
- **Set your own times.** The recap, finish notification, break reminder and session cleanup each show their time in settings, and the desktop app lets you type any number. The terminal's `/settings` steps through presets and keeps a number you typed until you change it. If you had one turned off, it stays off.
- **`/cd` gives you a command to paste.** It copies the command that reopens this chat in the other folder. Before this it restarted Gray in the folder you were already in.
- **After a usage limit resets, work continues in a new chat.** It starts with the same handoff as `/continue`, so the first request no longer resends the whole old conversation. Older gray versions still continue in the same chat.
- **Skills load only when you ask.** The prompt no longer lists every installed skill or tells the model to load one whenever a task looks similar. One line says how to load a skill by name and how to search by keyword.

### Removed
- **`/chdir`, `/perms` and `/access` are gone.** Use `/cd` and `/permissions`.
- **`/repguard` and the repeat-call warning are gone.** Repeating a tool call is often deliberate, and the warning stayed in every later request.
- **The `request_user_input` tool and the questions part are gone.** Models no longer get a tool for asking you questions or a prompt nudge to use one. Approval prompts, `/cd`, updates, export and secret requests still ask you directly.

## [0.6.4] - 2026-12-17

### Fixed
- **Models know secrets exist.** The secrets part adds a short prompt note naming the stored secrets (never their values), the `{{secret:NAME}}` syntax and `secret_request`. Before, a model only saw the tool name in a long list.
- **The "Earlier turns" command in a `/continue` note works.** It cited the last reply, but `recall` looks turns up by their prompt, so it always answered "no turn".

### Changed
- **`request_user_input` declares itself a direct tool.** Versions of Gray after 0.2.51 send it to the model as a JSON tool because the plugin asks for it, not because Gray knows its name. The field is `direct_tool`. Gray 0.2.51 ignores it and keeps sending the tool by name, and the older `direct` flags on `skill` and `skills_install` are unchanged for Gray 0.2.50 and earlier.

## [0.6.2] - 2026-11-29

### Fixed
- **The update notice no longer lingers after you update.** The cached "ready" version is compared with the installed one, so `✦ 0.2.39 ready` disappears once 0.2.39 is running.

### Changed
- **The usage-limit resume notice is a card.** "Resuming in 2h 27m" shows over a dim "usage limit reset" line.

## [0.6.1] - 2026-11-29

### Fixed
- **Questions always reach the user.** `request_user_input` no longer offers `blocking: false`. Gray resolves non-blocking asks without drawing them, so those questions were never shown while the model was told "no answer yet". Every question is now displayed and waits for an answer.
- **`gray secrets list` aligns its columns.** The NAME column is sized to the longest name.

## [0.6.0] - 2026-11-28

### Added
- **`/continue` moved here from Gray core** as the `continue` part. It carries the current chat, a chat named by id or id prefix, or the latest chat in this directory into a fresh session with the last request, where it left off (markdown bold stripped), and a `kit recall` line for earlier turns. Extra words after the id are appended to the handoff.

## [0.5.0] - 2026-11-24

### Changed
- Renamed the package to `gray-essentials` (`essentials`) and the overview command to `/essentials`. Parts, part commands and on-disk state are unchanged; `~/.gray/qol/` and `/qol` keep working, and settings still read `extras.json`.

## [0.4.0] - 2026-11-23

### Added
- **Skills (`gray-skills` folded into `gray-extras`)**: skill discovery across `~/.gray/skills`, `~/.claude/skills`, `~/.config/opencode`, `~/.agents/skills`, and project skill dirs; `<available_skills>` prompt listing with context-budgeted description clipping; `skill`, `skills_search`, and `skills_install` tools; `/skills` slash command with dynamic per-command completion publishing.
- **Secrets (`gray-secrets` folded into `gray-extras`)**: `secret_request` tool with masked inline terminal prompt (`host.secret` capability), `tool/before` placeholder rewriting into the `exec --env` wrapper, refusal of `secret-tool` and state-touching commands, required `tool/after` output masking (raw, base64, URL-encoded), 0600 session socket and reaper, `/secrets` slash command, `gray secrets set|rm|list|exec|elevate-setup` CLI routing, and `gray-askpass`.

## [0.3.0] - 2026-11-23

### Changed
- Renamed package to `gray-extras` (`extras`) and folded vim mode, themes, permissions, and questions.

## [0.2.0] - 2026-11-15

### Added
- **`host.links`**: the issue-link rules now declare their own capability instead of riding on `host.say`.
- **`/export`** writes the transcript to the clipboard, a markdown file or a text file.
- **`/cd` and `/chdir`** switch the session's working directory.
- **Settings rows** in `/settings` for every quality-of-life feature, so each one can be turned off.
- Template commands declared in the manifest, refreshed with `host/commands_changed`.

### Changed
- **The features moved out of gray core into this plugin**, on the host API: the away recap, auto-continue, the break reminder, notifications, auto-title, suggestions, prompt templates, issue links, the interrupted hint and session cleanup. Core only keeps the generic host methods.
- **`turn_end` reads a settled transcript** and accumulates live usage per turn.
- **Session pruning asks `host/sessions` for the full list** instead of guessing from the current project.
- The package is named `gray-quality-of-life`; the catalog name stays `quality-of-life`, the `/qol` command and `~/.gray/qol` data directory are unchanged.
- Slash-command descriptions come from the manifest.

## [0.1.3] - 2026-10-28

### Fixed
- Reports its catalog name so `gray plugin list` shows one entry.
