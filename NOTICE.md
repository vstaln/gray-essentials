# Notices

`src/keep_awake.rs` is adapted from OpenAI Codex
(`codex-rs/utils/sleep-inhibitor`). It was changed for gray: the helper lives as
long as a pipe rather than its parent thread, elogind is supported, and macOS
and Windows use `caffeinate` and `SetThreadExecutionState`.

Upstream: https://github.com/openai/codex
Copyright 2025 OpenAI
Licensed under the Apache License, Version 2.0:
https://www.apache.org/licenses/LICENSE-2.0
