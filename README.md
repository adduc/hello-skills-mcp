# hello-skills-mcp

A sample Streamable HTTP MCP server in Rust that serves a
[skill](skills/greet/SKILL.md) using the MCP **Skills extension**
(SEP-2640, `io.modelcontextprotocol/skills`). Built on the official
[`rmcp`](https://crates.io/crates/rmcp) SDK (3.x), mounted on axum.

## What it demonstrates

| Piece | Implementation |
|---|---|
| `server/discover` (MCP 2026-07-28) + legacy `initialize` | Handled by `rmcp`; the extension is advertised from `get_info()` via `enable_skills_with_directory_read()` |
| `skills/list`, `skills/get` | Delegated to `rmcp`'s `SkillCatalog`, which snapshots `skills/` at startup and computes each file's `sha256:` digest and byte size |
| `resources/read`, `resources/directory/read`, `resources/list` | Served from the same snapshot, so bytes always match the manifest |
| Tools | `greet` (friendly/formal) and `reverse_text`, dispatched manually in `call_tool` |

Transport: `StreamableHttpService` on `POST /mcp`, configured stateless
(`legacy_session_mode: false`) with plain-JSON responses, so every request
carries its own metadata (`_meta`, `MCP-Protocol-Version`, `Mcp-Method`,
and `Mcp-Name` for resources/tools).

## The sample skill

`skills/greet/` — a directory with a `SKILL.md` (YAML frontmatter `name` must
match the folder name) plus a supporting file, `references/tone.md`. The
workflow in `SKILL.md` tells the model to read the tone guide, pick a style,
then call the `greet` tool and relay its output verbatim. To add a skill,
drop another `SKILL.md` directory under `skills/` and restart the server.

## Run

```sh
cargo run --release          # run from this directory; binds 127.0.0.1:18080
cargo run -- --bind 127.0.0.1:9000 --skills-dir ./skills   # or set BIND / SKILLS_DIR
```

## Test

```sh
cargo test                   # spawns the binary on a free port and speaks HTTP
```

The integration test checks that `server/discover` advertises the extension,
that `skills/list`/`skills/get` return a complete manifest, and that
`resources/read` bytes verify against the manifest's digest and size.

## Use from Claude Code

```sh
cargo build --release
./target/release/hello-skills-mcp &   # keep it running
claude mcp add --transport http hello-skills http://127.0.0.1:18080/mcp
```

Then `/mcp` → **hello-skills** → **View skills**, or invoke `/hello-skills:greet`.

## Notes

- MCP 2026-07-28 requires every request to carry `_meta` with
  `io.modelcontextprotocol/protocolVersion` and
  `io.modelcontextprotocol/clientCapabilities` — real clients do this
  automatically; see `tests/http_protocol.rs` for the shape.
- The catalog skips hidden files (`.…`) and skills over 512 files / 16 MiB,
  matching the extension limits.
- For public deployments, set `allowed_hosts`/`allowed_origins` on
  `StreamableHttpServerConfig` instead of relying on the loopback defaults.