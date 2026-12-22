# Phosphor and Files

Files can be a tool for Phosphor (or any local model that does tool calls):
search every drive, find duplicates, and propose tidy-ups. It's off until you
switch on **Preferences › Let Phosphor use Files**.

## The fence

Files checks every path in every request, and every path in every result,
against this:

- every drive **except the boot drive**: allowed;
- on the boot drive, only your **Downloads, Pictures, Videos, Documents**
  (the XDG folders): allowed;
- everything else: refused, with a message saying why.

Phosphor can never delete permanently and can never apply a plan. It can
only *propose* one; you see it in Files and press Apply or Cancel. Undo puts
everything back. `phosphor-fi --scope` prints the fence for this machine.

## The link

JSON, one request per line, over `$XDG_RUNTIME_DIR/phosphor-fi.sock`. The
socket is owner-only (0600) and local; nothing is on the network.
`phosphor-fi --cmd '<json>'` sends one request from a terminal.

```
$ phosphor-fi --cmd '{"cmd":"search","query":"halowen type:video"}'
{"ok": true, "data": [{"path": "/mnt/media/Halloween party.mkv", "is_dir": false, "score": 0.74, "size": 333480}]}
```

| `cmd` | Arguments | Returns |
|---|---|---|
| `ping` | | `"pong"` |
| `list_tools` | | the tool definitions |
| `drives` | | label, mount point, fs, boot/removable/network, what Phosphor may use |
| `search` | `query`, `roots` (optional), `limit` (100), `hidden` | hits, best first |
| `find_duplicates` | `roots` (optional), `min_size` | groups of identical files, bytes that could be freed |
| `propose_organize` | `title`, `moves: [{from,to}]`, `trash: [paths]` | `plan_id`, `"waiting"`, or every problem found |
| `plan_status` | `plan_id` | `waiting`, `applied`, `partly applied`, `cancelled`, `failed`, `undone` |

With `roots` empty, `search` and `find_duplicates` use every place inside
the fence.

## Wiring it into Phosphor

`phosphor-fi --tool-schema` prints the tools as OpenAI-style function
definitions. Phosphor's tool runner sends `{"cmd": <name>, ...arguments}` to
the socket and passes the reply back to the model. The tool-runner side lives
in Phosphor's own repo and is planned for a Phosphor release (see
ROADMAP.md); Files's side is complete and testable today with `--cmd`.

Phosphor must use the socket, not run `phosphor-fi --search` itself: the
command line is for *you* and isn't fenced.
