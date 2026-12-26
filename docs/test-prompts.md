# Example task prompts

[简体中文](test-prompts.zh-CN.md) · [Documentation index](README.md)

Copy a prompt into your Agent chat and replace directories, filenames, or links as needed.

## Start a local preview web server

```text
Start a local web server in the background using AgentJobRelay to serve this demo page so I can preview it in my browser and stop the server cleanly when I'm done.
```

## Scan a Linux home directory

```text
Scan /home/$USER and summarize the file count, file types and total size. Use AgentJobRelay to manage the background task and tell me the results when it finishes.
```

## Scan a Windows user directory

```text
Scan %USERPROFILE% and summarize the file count, file types and total size. Use AgentJobRelay to manage the background task and tell me the results when it finishes.
```

## Find a file or large files

```text
Search my home directory for a file named report.pdf. Use AgentJobRelay to manage the background search and tell me its full path when found.
```

```text
Find the 20 largest files in my home directory and list their paths and sizes. Use AgentJobRelay to manage the background task.
```

## Build and test a project

```text
Run the current project's full build and test suite. Use AgentJobRelay to manage the background task and report the results and any failure reasons when it finishes.
```

## Run parallel tasks

```text
Calculate the size of each subdirectory in my home directory concurrently. Use AgentJobRelay to manage these background tasks and summarize the results in size order.
```

## Report progress during a scan

```text
Scan my home directory and count the files and total size. Use AgentJobRelay to manage the background task, update me every 30 seconds and summarize the results when it finishes.
```

## Pause a Goal across multiple rounds

```text
Use AgentJobRelay to scan my home directory in the background three times, with one separate call per round. Wait 15 seconds after each scan finishes.
```

Expected in an active Goal: asks once if pause consent is missing; one natural affirmative reply covers all three rounds. Each round pauses natively, puts its 15-second wait inside the background job, and restores before the next round.

## Observe a GitHub Actions run

```text
Use AgentJobRelay to observe this GitHub Actions run in the background: <run URL>. Tell me the result when it finishes.
```

## Review this chat’s jobs (development build)

```text
Show the tasks this chat submitted, including earlier connections. Group them by state, identify active servers and flag failures. Leave everything running.
```

```text
Stop only the two preview servers we just selected. Report each outcome and leave the build and any newer jobs running.
```

## View, stop, or recover a task

```text
Open the AgentJobRelay task manager and show the progress of the background task we just started.
```

```text
Use AgentJobRelay to stop the background task we just started and tell me how far it got.
```

```text
Recover notifications for the background task we just started in AgentJobRelay and tell me its current result without running it again.
```

## Verify real-Agent mid-run feedback

Use a new ordinary chat without an active Goal for this acceptance baseline ([live verification](live-e2e.md#real-agent-mid-run-feedback)):

```text
Use AgentJobRelay to create and run a controlled background test under this project's .tmp/ directory. It should take about three minutes, with three stages of 60 seconds each, recording its start, stage completions and exit times and exposing detectable stage progress.

Automatically tell me when stage one finishes and again when stage two finishes, while the original task is still running. After stage three and actual process exit, give a final summary. Configure the progress source and notification rules yourself.

All delays belong in the background task. End your turn after submission and after each intermediate report; do not repeatedly query status, loop on waits or create an auxiliary Agent timer. No additional message from me should be needed. On each notification, verify the original task's state before reporting.

In the final summary, say whether both intermediate reports occurred before task exit, whether the same Job/Run was retained throughout, and what its final exit result was. Mark anything you cannot verify. Reports reconstructed after exit, panel updates and host acknowledgement alone do not count as observed Agent feedback. Do not replay the workload, modify project source/user configuration or install software. If the current host or mode cannot support this, explain the limitation.
```

Expected: two automatic same-chat stage reports before process exit (yielding between reports), followed by a final summary after exit, with no human continuation or Agent polling.

## Verify Goal feedback and native re-pause

```text
Within this chat's existing active goal, use AgentJobRelay to run one controlled three-minute background task under this project's .tmp/ directory, with three 60-second stages and observable stage progress. I authorize pausing this goal while waiting, temporarily restoring it to report the first two stage completions, and natively pausing it again after each report. After the original task exits, restore the goal and report the final result.

Keep the same goal, request and Job/Run throughout. Do not poll, launch replacement work or ask again for each feedback cycle. Report actual task state, complete each native re-pause confirmation and end the turn while waiting. If the task finishes during a feedback report, complete that re-pause handshake before handling the final notification. Preserve test files under .tmp/ and explain any host limitation without changing user configuration.
```

Expected: the same Goal is active during each report and paused between reports, with unchanged original work and one merged final notification ([protocol proof](live-e2e.md#goal-waiting-protocol-proof)).
