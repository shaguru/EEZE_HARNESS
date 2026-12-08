# Protocol version

This release is generated and tested against:

* Codex CLI: `codex-cli 0.174.0`
* Windows package: `@openai/codex` `0.174.0-win32-x64`
* Release binary SHA-256: `943AD74573CE3D54E8D052600CE1A43E2AEEBA8B9622743915EC4505C94409C4`
* Official package source: https://github.com/openai/codex

The checked-in bindings are generated with:

```powershell
codex.exe app-server generate-json-schema --out .\generated\json-schema
codex.exe app-server generate-ts --out .\generated\ts
```

The harness uses raw `serde_json::Value` at the transport boundary and validates the operations it sends. This keeps unknown future fields from crashing the client while `validate_binary` prevents silently mixing schemas from another release.

Compatibility finding: `untrusted` remains in the generated `AskForApproval` type, but this exact executable rejects it as a startup config value. The harness therefore uses the supported `on-request` mode with `read-only` by default and explicit `approvalsReviewer: user`. A Rust integration smoke test now exercises the actual launcher arguments, handshake, model list, and Job Object shutdown.

Official package provenance: npm tarball `https://registry.npmjs.org/@openai/codex/-/codex-0.174.0-win32-x64.tgz`, integrity `sha512-mtEih+wFTZwiWqY+zpuf7PIknEDUUAob5s3Cr5uRu4YeNYUZr9kJrNEZGLmYLs23gUj4Xu4kja1MpKiEr7DlEQ==`. The installed binary was independently compared with this freshly downloaded package.

Implemented and exercised operations include `initialize`, `initialized`, `model/list`, `account/read`, `account/login/start`, `account/login/cancel`, `account/logout`, `thread/start`, `thread/resume`, `thread/read`, `thread/list`, `thread/turns/list`, `thread/archive`, `turn/start`, `turn/interrupt`, `windowsSandbox/setupStart`, and approval responses for `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `execCommandApproval`, `applyPatchApproval`, and `item/permissions/requestApproval`.

The UI handles `turn/started`, `turn/completed`, `item/started`, `item/completed`, `item/agentMessage/delta`, command output deltas, file-change patch updates, turn diffs, account updates, login completion, warnings, and errors. Unsupported server requests receive a capability error or remain visible for safe cancellation; they are never silently accepted.
