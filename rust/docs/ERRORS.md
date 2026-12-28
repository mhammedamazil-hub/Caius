# Error codes

Caius includes a stable, machine-readable `code` with error events and failed
client requests. The human-readable `message` can contain details from a model,
a tool, or the operating system; clients should use the code for control flow and
show the message to the user.

## Provider and run errors

These codes come from `ProviderError::code()` and the agent's error events.

| Code | Meaning | Retryable by Caius? |
|---|---|---|
| `provider_auth` | The provider rejected the API key or credentials. | No; fix the key or provider configuration. |
| `model_not_found` | The requested model does not exist at that provider. | No; choose a model listed by `caius provider models`. |
| `rate_limited` | The provider asked Caius to slow down. | Yes, subject to the retry and limit policy. |
| `provider_unavailable` | The provider is overloaded or returned a server error. | Yes. |
| `context_too_long` | The conversation exceeds the model's context. | Caius may compact and retry once; otherwise no. |
| `network` | The connection failed or the response ended early. | Yes. |
| `bad_request` | The provider rejected the request shape or parameters. | No; correct the request or configuration. |
| `config` | Provider configuration or URL validation failed. | No; fix the configuration. |
| `cancelled` | The user or daemon cancelled the operation. | No; start a new run if needed. |
| `setup` | The agent could not initialize its provider or MCP tools. | No; fix the reported setup problem. |
| `run_failed` | The run failed for a non-provider reason. | No; inspect the message and retry deliberately. |

## Client request errors

| Code | Meaning |
|---|---|
| `bad_message` | The incoming message was malformed or failed protocol validation. |
| `permission_denied` | The client or remote device does not have the required scope. |
| `failed` | The requested admin operation failed; the message contains the cause. |

Error messages are redacted before they are shown or sent to another device.
Keys and credential-file contents must never be used as error-code values or
included in logs.
