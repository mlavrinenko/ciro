# Writing a ciro alternative guide

Show how to use an existing CLI, not how to build a wrapper. Give each tool a folder under `maybe/` with a short, readable example and static settings. Keep shared inputs in `maybe/`. Show the raw CLI call. Keep Nix provisioning in `maybe/Justfile`, not in the example. No wrappers, argument parsing or test helpers. Record the tested version and note any limits:

1. Send only explicitly supplied input. Put stable stdin context first and the changing question last to allow prefix caching. No implicit system text, workspace files, history, skills, MCP or other tool definitions. No tool execution or auxiliary model calls.
2. Accept a user-provided JSON Schema. Distinguish provider-enforced structured output from a schema in the prompt, JSON mode, local validation, and a CLI's JSON transcript. Say which guarantees hold. Never pass an invalid answer through as a validated result.
3. Demonstrate prefix caching with two independent calls. Keep the context and schema identical and change only the final question. Use a fresh SubQ `prompt_cache_key` per run, shared by both calls. A new key doesn't guarantee a cold cache. Show both usage reports, including the second call's actual cache reads. Missing counters are not evidence of a hit.

Add a column to the README comparison with GitHub source links to specific lines. Pin external references to the tested release.

Use the same small example across tools: extract verification recipes from `Justfile` using `maybe/checks.schema.json`. Do not execute generated commands.

Verify the actual provider payload with a native dry run or a loopback endpoint and dummy credentials. Inspect all roles, ordering, schema fields, tool declarations and request count. Check source or help for what each setting controls. Don't infer behavior from a plausible answer. Keep secrets out of traces, avoid paid calls by default, and document unavoidable additions and their effect on caching.
