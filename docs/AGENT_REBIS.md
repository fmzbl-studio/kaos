# Running Rebis inside a Kaos turn

Try this with a configured model.

```sh
kaos chat 'Use rebis_eval with |(+ 19 23)| and report the value and call count.'
```

The program returns **42** with zero inner model calls. Chat itself still
uses the provider. A pipeline such as `(-> "Draft a title" "Shorten it")`
uses two calls and returns the second answer to the agent.

| Path | Behavior |
| --- | --- |
| Chat and coding agents | `rebis_eval` returns a value or diagnostic in the same turn. Programs share up to three text calls to the selected model. Set `KAOS_REBIS_MAX_CALLS=0` for local computation only inside those programs. |
| Hosted Rebis run | The host supplies modules and its own limits. Child agents cannot evaluate another nested program. |
| Abraxas proposals | A proposed program still goes through planning and acceptance. |

Chat programs get no Kaos tools or external modules. Use [Rebis in Kaos](REBIS.md)
for full runs.
exercise history retrieval across restarts.
