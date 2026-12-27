# Generation and scheduled work

Run the API migrations before starting the scheduler. Invoke the API binary with `schedule:run` once per minute using the same database, model and media settings as the API. It releases abandoned work, drains up to eight jobs and expires old push revocations each minute. Learning pushes run every 15 minutes. A scheduler can overlap another run. PostgreSQL locks due rows with `SKIP LOCKED` and renews the ten-minute lease before each model call.

The API queues work in the transaction that changes the topic or document. Providers run after commit. Publication checks the lease, current target and source versions, then commits the generated content and removes the job together. A lost response can incur a second provider charge on retry. Every dispatch reserves usage first. Transient errors have up to three attempts with a minute between attempts. A learner or company daily cap defers work to UTC midnight. Rate-limited work resumes after one minute. Saved drafts can resume at self-check while the model and source versions still match.

## Settings

Generation is off without a model. Company work also requires `COMPANY_GENERATION_ENABLED=true`. Configure only an approved provider for company documents. Prompts can include document text.

- Set `LLM_PROFILE` and `LLM_MODEL` for text jobs. Use `baseten` with `BASETEN_API_KEY`, or `ollama` with an OpenAI-compatible `LLM_BASE_URL` including the version path and optional `LLM_API_KEY`. An explicit base URL overrides the selected profile's endpoint. HTTP is accepted only for loopback Ollama.
- `JOB_MODELS` overrides the default by purpose. For example, `{"diagram":{"provider":"baseten","model":"approved-image-model"}}` enables image requests with an explicit mapping. The provider must support PNG output as base64 from `images/generations`. Text uses `chat/completions`. Items also require `self_check`.
- `LLM_CALLS_PER_MINUTE`, `LLM_DAILY_TOKENS` and `LLM_DAILY_USD` are optional global limits. The dollar limit requires `LLM_PRICES` keyed by model, for example `{"text-model":{"in":1,"out":3},"image-model":{"image":0.04}}`. Text prices are USD per million tokens and image prices are USD per image. Reservations estimate input from prompt bytes plus overhead and include the requested maximum output. Unknown usage keeps its reservation. Actual charges depend on provider metering.
- The daily limits are 150 calls per guest, 500 per account and 400 per company. Shared company question generation counts against the company. Stopping the scheduler pauses processing while retaining queued work.

The server-side `jobs::generation::create_topic` accepts a validated session's user ID. The frozen mobile API has no personal topic creation route. The diagram POST returns the existing unavailable response until the worker stores a PNG. Media GET only reads storage.
