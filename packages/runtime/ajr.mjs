#!/usr/bin/env node
// Match the online ChatGPT/Codex plugin.
if (process.argv[2] !== "codex") process.argv.splice(2, 0, "codex");
await import("./cli.mjs");
