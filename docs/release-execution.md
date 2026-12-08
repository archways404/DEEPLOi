# Release execution and terminal evidence

DEEPLOi derives the operator-facing **Source → Validate → Build → Stage → Verify → Promote** pipeline from the durable release, job, attempt, and event ledgers. The stage model is a presentation of recorded work, not a second workflow state machine.

## Failure and retry contract

- A failed or canceled run identifies the last stage that actually started. Later stages are marked skipped.
- Process stdout and stderr are bounded and secret-redacted before persistence. Exit codes remain structured metadata.
- Retrying promotion work retains its attempt count, maximum attempts, and next eligible lease time.
- A failed promotion keeps the existing route unchanged. A failed pre-promotion stage requires a corrected immutable release.
- Pausing a terminal freezes the displayed snapshot. Resuming shows the latest polled snapshot or opens a replacement event stream.
- Deployment logs and Kubernetes pod logs open in the bottom terminal panel. Keep working in the page while logs stream, resize the panel with its handle or arrow keys, and collapse it with Escape when the panel has focus. Deployment log URLs can be shared and reopened.

## Acceptance matrix

| Behavior | Evidence |
| --- | --- |
| Successful source, build, stage, readiness, and promotion | `live-public-dockerfile.mjs`, `live-compose-acceptance.mjs`, and the successful Homelab Demo release in `live-issue-recovery.mjs` |
| Compilation/build failure with an exact failed stage and exit status | `operator-smoke.spec.js` release execution scenario and Rust release-pipeline tests |
| Runtime/readiness failure without an unsafe promotion | The failed Launchpad Demo release in `live-issue-recovery.mjs` |
| Queued and in-flight cancellation with candidate cleanup | `live-remote-lifecycle.mjs` and the canceled-stage Rust API test |
| Retry attempt and next-lease context | `release_pipeline_preserves_retry_context_for_the_active_stage` |
| Stream disconnect and reconnect | `live-terminal.test.jsx` |
| Secret redaction and bounded output | Rust security/runtime tests plus public Dockerfile, Compose, and remote-destination acceptance |
| Keyboard stage selection and terminal controls | `operator-smoke.spec.js` and `accessibility.spec.js` |
| 280–414 px containment | Design responsive gate, browser reflow tests, and live issue-recovery acceptance |

The demo data is deliberately idempotent. Existing demo volumes are upgraded on startup with a complete successful run and a complete readiness-failure run, including stage-linked terminal events. The examples are marked simulated and never contain a usable repository credential or secret value.

