Use binding/submission rules from `instructions delegate`. Check `job_doctor` for `remote_execution` / `github_actions_observation`.

## Remote task (`spec.command`)

Pin `target_id` (from `remote init`) and transport. Put remote `cwd`, `env` and runner rules in `remote.intent.spec`; omit `session`, `idempotency_key`, `after`, `after_join` and `notify_terminal` inside the launch spec.

```json
{"kind":"remote","remote":{"target_id":"<id>","transport":{"program":"ssh","args":["-T","-o","BatchMode=yes","-o","StrictHostKeyChecking=yes","<host>","<remote-serve-cmd>"]},"intent":{"kind":"launch","spec":{"cwd":"<abs-remote-dir>","command":{"kind":"exec","program":"cargo","args":["test"]}}}}}
```

For existing runs use `intent:{"kind":"attach","run":{"job_id":"<id>","run_id":"<run>","attempt":1}}` (stopping read-only attach leaves the remote run active). Transport loss leaves remote outcome unknown—never replay.

## Remote + local DAG workflows

Never wrap `ssh ... && rsync ...` in a local shell job. Submit remote steps (`kind:"remote"`) and local pull/eval steps (`kind:"exec"`) together in `job_start_batch` with `after` edges (including multi-remote fan-in joins `after:[{"key":"r1"},{"key":"r2"}]`, `after_join:"all"|"any"`, and `on:"completed"|"failed"|"terminal"`) and `workflow:{"title":"...","fail_fast":true}` for atomic admission and one merged wake. Upstream failures skip impossible descendants with transitive `root_cause`. Rely on exit status first; fetch remote logs only on demand via `job_search_logs` or `job_logs(tail=true)`.

## GitHub Actions & remote alerts

- **GitHub Actions:** `{"kind":"github_actions","workflow":{"repository":"owner/repo","run_id":123,"attempt":1}}` (read-only).
- **Forward remote alerts:** Require `job_doctor.remote_alert_feedback`. Set remote rule `notify_agent:false` and add outer rule `{"condition":{"kind":"remote_alert","rule_id":null,"cooldown_seconds":600},"action":"alert","notify_agent":true}`.
