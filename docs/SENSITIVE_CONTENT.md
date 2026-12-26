# Sensitive Clipboard Content

`clipcatd` filters sensitive clipboard content by MIME type before storing it in history.

## How it works

- During clipboard capture, `clipcatd` checks advertised MIME types and ignores the clip when any MIME type matches `[watcher].sensitive_mime_types`.
- The default configuration includes `x-kde-passwordManagerHint`.

```toml
[watcher]
sensitive_mime_types = ["x-kde-passwordManagerHint"]
```

## KeePassXC

KeePassXC commonly marks copied passwords with `x-kde-passwordManagerHint`, so the default `sensitive_mime_types` setting is usually enough to prevent those passwords from being stored.

If you use a custom config, make sure the value is still present.

## 1Password and similar apps

Some password managers do not expose a dedicated sensitive MIME atom. For example, a 1Password clipboard payload may only advertise generic targets such as `text/plain;charset=utf-8` / `UTF8_STRING`, which are indistinguishable from normal text copies.

In this case, MIME-based filtering cannot reliably detect secrets. You can use conservative fallbacks in `[watcher]`:

```toml
[watcher]
# Ignore likely secrets by pattern (example only; adjust for your workflow).
denied_text_regex_patterns = []

# Ignore very short/long text clips.
filter_text_min_length = 1
filter_text_max_length = 20000000

# Disable a selection watcher if needed.
# enable_primary = false
```

Notes:

- Regex/length rules are best-effort and may filter non-secret content.
- Clipboard capture depends on what the source application publishes to X11/Wayland.
- `clipcatd` currently does not filter by application/window class.
