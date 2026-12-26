Use the binding and receipt steps in `instructions delegate`. Check `job_doctor` for remote_execution or github_actions_observation. Use one of these objects as `spec.command` with the actual target details.

## Remote task

Pin the target_id from `remote init` and the configured transport. Put remote cwd, env and runner rules in remote.intent.spec. Omit session and idempotency_key inside the launch. The origin manages both.

```json
{"kind":"remote","remote":{"target_id":"<target-id>","transport":{"program":"ssh","args":["-T","-o","BatchMode=yes","-o","StrictHostKeyChecking=yes","<host-alias>","<fixed-remote-serve-command>"]},"intent":{"kind":"launch","spec":{"cwd":"<absolute-remote-directory>","command":{"kind":"exec","program":"cargo","args":["test"]}}}}}
```

To observe an existing remote run, replace intent with `{"kind":"attach","run":{"job_id":"<remote-job>","run_id":"<remote-run>","attempt":1}}` using its exact attempt. Stopping read-only observation leaves the target running. Only explicitly controlled attachments can request remote cancellation.

Keep the original IDs, key and inputs across reconnects. Transport loss leaves the remote outcome unknown. Require exact target/run/attempt evidence.

## GitHub Actions

Pin a workflow attempt. Observation is read-only. Keep credentials in the configured environment or token references.

```json
{"kind":"github_actions","workflow":{"repository":"owner/repository","run_id":123,"attempt":1}}
```

## Forward remote alerts

Require origin job_doctor.remote_alert_feedback, authorized feedback and the caller binding. Configure remote runner rules with notify_agent=false. Add this rule to the outer spec.monitor_rules.

```json
{"condition":{"kind":"remote_alert","rule_id":null,"cooldown_seconds":600},"action":"alert","notify_agent":true}
```

Set rule_id to select one remote rule. Live edits require observer support. Remote alerts carry bounded evidence and may be coalesced. They never select a chat or grant Goal or stop authority. Read job_inspect remote_feedback for missing evidence.
