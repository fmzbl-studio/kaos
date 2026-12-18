"""FINL.md P4: a benchmark that did not record calls/tokens/cost refuses to summarize."""
REQUIRED = ("calls", "tokens", "cost_usd")
ALIASES = {"tokens": ("tokens", "prompt_tokens", "total_tokens")}


def missing_fields(rows):
    missing = set()
    for row in rows:
        for field in REQUIRED:
            names = ALIASES.get(field, (field,))
            value = None
            for name in names:
                if name in row and row[name] not in ("", None):
                    value = row[name]
                    break
            if value is None:
                missing.add(field)
    return sorted(missing)


def require_complete(rows, allow_incomplete=False, source="benchmark"):
    missing = missing_fields(rows)
    if missing and not allow_incomplete:
        raise SystemExit(
            f"{source}: REFUSED to summarize: missing recorded {', '.join(missing)} "
            f"on at least one attempt (pass --allow-incomplete only for historical diagnostics)"
        )
    if missing:
        print(f"WARNING: {source}: historical/incomplete rows missing {', '.join(missing)}", flush=True)
    return missing
