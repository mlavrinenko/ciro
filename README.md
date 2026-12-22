# ciro

Context in, response out.

```bash
cargo install ciro
ciro 4o 'Explain this' < input.txt
ciro review@4o 'Review this' < input.txt
ciro 4o prompt.txt < input.txt
```

`~/.config/ciro/providers/openai.json`

```json
{
  "name": "openai",
  "engine": "openai",
  "display_name": "OpenAI",
  "api_key_env": "OPENAI_API_KEY",
  "base_url": "https://api.openai.com/v1",
  "models": [{ "name": "gpt-4o-mini" }]
}
```

`~/.config/ciro/profile/4o.json`

```json
{
  "provider": "openai",
  "model": "gpt-4o-mini",
  "system": "You are concise."
}
```

`~/.config/ciro/prompts/review.md`

```markdown
Review the diff for bugs.
```
