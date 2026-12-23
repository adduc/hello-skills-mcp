//! Sample Streamable HTTP MCP server serving a skill via the SEP-2640
//! Skills extension.
//!
//! Skills live on disk under `skills/` (override with `--skills-dir <path>`
//! or `SKILLS_DIR`). `rmcp`'s `SkillCatalog` snapshots them at startup and
//! computes the SHA-256 digests / sizes in every manifest; this server just
//! delegates `skills/list`, `skills/get`, `resources/read` and
//! `resources/directory/read` to the catalog, and adds two demo tools.
//!
//! Run from the project root: `cargo run --release` (binds 127.0.0.1:18080,
//! override with `--bind <addr>` or `BIND`). Then wire it into a client,
//! e.g. Claude Code:
//!   claude mcp add --transport http hello-skills http://127.0.0.1:18080/mcp
//!
//! Protocol note: `rmcp` 3.x answers `server/discover` (MCP 2026-07-28) and
//! still answers legacy `initialize`, and advertises the
//! `io.modelcontextprotocol/skills` extension (with `directoryRead`) from
//! `get_info()` below.

use std::sync::Arc;

use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::skill_catalog::SkillCatalog,
    model::*,
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};

#[derive(Clone)]
struct HelloServer {
    skills: Arc<SkillCatalog>,
}

impl ServerHandler for HelloServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_skills_with_directory_read()
                .build(),
        )
        .with_server_info(Implementation::new(
            "hello-skills-mcp",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(
            "Demo server. Use the `greet` skill for greeting workflows; \
             tools: greet, reverse_text.",
        )
    }

    // --- Skills extension (SEP-2640) -------------------------------------
    async fn list_skills(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListSkillsResult, ErrorData> {
        Ok(self.skills.list_skills())
    }

    async fn get_skill(
        &self,
        request: GetSkillRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetSkillResult, ErrorData> {
        self.skills.get_skill(&request.uri)
    }

    async fn read_resource_directory(
        &self,
        request: ReadResourceDirectoryRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceDirectoryResult, ErrorData> {
        self.skills.read_resource_directory(&request.uri)
    }

    // --- Resources: skill files are served through this primitive --------
    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(self.skills.resources()))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        self.skills
            .read_resource(&request.uri)
            .map(Into::into)
            .ok_or_else(|| ErrorData::resource_not_found(request.uri, None))
    }

    // --- Demo tools -------------------------------------------------------
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(vec![
            tool(
                "greet",
                "Greet a person by name. `style` is \"friendly\" (default) or \"formal\".",
                r#"{
                    "type": "object",
                    "properties": {
                        "name":  { "type": "string" },
                        "style": { "type": "string", "enum": ["friendly", "formal"] }
                    },
                    "required": ["name"],
                    "additionalProperties": false
                }"#,
            ),
            tool(
                "reverse_text",
                "Reverse a string character by character.",
                r#"{
                    "type": "object",
                    "properties": { "text": { "type": "string" } },
                    "required": ["text"],
                    "additionalProperties": false
                }"#,
            ),
        ]))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = request.arguments.unwrap_or_default();
        let text = match request.name.as_ref() {
            "greet" => {
                let Some(name) = args.get("name").and_then(|v| v.as_str()) else {
                    return Ok(CallToolResult::error(vec![ContentBlock::text(
                        "greet requires a string argument `name`",
                    )])
                    .into());
                };
                match args
                    .get("style")
                    .and_then(|v| v.as_str())
                    .unwrap_or("friendly")
                {
                    "formal" => format!("Good day, {name}."),
                    _ => format!("Hello, {name}!"),
                }
            }
            "reverse_text" => {
                let Some(text) = args.get("text").and_then(|v| v.as_str()) else {
                    return Ok(CallToolResult::error(vec![ContentBlock::text(
                        "reverse_text requires a string argument `text`",
                    )])
                    .into());
                };
                text.chars().rev().collect()
            }
            other => {
                return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "unknown tool: {other}"
                ))])
                .into());
            }
        };
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }
}

fn tool(name: &'static str, description: &'static str, input_schema: &str) -> Tool {
    let mut tool = Tool::default();
    tool.name = name.into();
    tool.description = Some(description.into());
    tool.input_schema = Arc::new(
        serde_json::from_str::<serde_json::Value>(input_schema)
            .expect("static input schema is valid JSON")
            .as_object()
            .cloned()
            .expect("static input schema is a JSON object"),
    );
    tool
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut skills_dir = std::env::var("SKILLS_DIR").unwrap_or_else(|_| "skills".into());
    let mut bind = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:18080".into());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--skills-dir" => skills_dir = args.next().expect("--skills-dir needs a value"),
            "--bind" => bind = args.next().expect("--bind needs a value"),
            other => eprintln!("ignoring unknown argument: {other}"),
        }
    }

    // Load the snapshot on a blocking thread: it does synchronous file I/O.
    let skills = tokio::task::spawn_blocking(move || SkillCatalog::from_dir(skills_dir))
        .await
        .expect("skills load task panicked")?;
    eprintln!("loaded {} skill(s) from disk", skills.skills().len());

    // One shared, immutable catalog behind every per-request handler.
    let skills = Arc::new(skills);
    let service = StreamableHttpService::new(
        {
            let skills = Arc::clone(&skills);
            move || {
                Ok(HelloServer {
                    skills: Arc::clone(&skills),
                })
            }
        },
        Arc::new(LocalSessionManager::default()),
        // Stateless (no session state): every 2026-07-28 request carries its
        // own metadata, and plain-JSON responses keep clients simple.
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true),
    );
    let app = axum::Router::new().route_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    let addr = listener.local_addr()?;
    eprintln!("listening on http://{addr}/mcp");
    axum::serve(listener, app).await?;
    Ok(())
}
