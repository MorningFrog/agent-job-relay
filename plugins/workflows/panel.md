## Show the task panel

Where embedded tabs are supported, run `ui <first-accepted-job-id> --no-open` after submission (or `ui --no-open` for panel-only requests without binding).

1. Inventory this chat’s tabs and reuse an existing tab matching the exact origin and path (ignoring query/fragment); create one only if absent.
2. Open the fresh URL beside the chat (`target.type=browser`, `placement=right`) and keep credentialed URLs out of notifications and repo files.
3. Panel failures never cancel jobs and must not delay Goal handoff.
