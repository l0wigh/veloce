//! One tool of an MCP server, seen as a Veloce tool.

use std::path::PathBuf;

use futures::future::BoxFuture;
use rmcp::model::CallToolRequestParams;
use serde_json::Value;
use veloce_policy::Access;
use veloce_proto::ToolDef;
use veloce_tools::{Call, Context, Tool};

use crate::manager::Manager;
use crate::{ServerSpec, output};

pub struct McpTool {
    pub(crate) manager: Manager,
    pub(crate) spec: ServerSpec,
    pub(crate) dir: PathBuf,
    /// Name given to the model.
    pub(crate) name: String,
    /// Name the server gave.
    pub(crate) original: String,
    pub(crate) description: String,
    pub(crate) schema: Value,
    pub(crate) read_only: bool,
}

impl McpTool {
    /// Name the server gave, the one the rules of the policy match.
    pub fn original(&self) -> &str {
        &self.original
    }

    pub fn server(&self) -> &str {
        &self.spec.name
    }

    /// Name given to the model.
    pub fn model_name(&self) -> &str {
        &self.name
    }

    /// What the server says of the tool, cut as the model reads it.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Whether the server declared the tool read-only.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
}

impl Tool for McpTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: self.name.clone(),
            description: self.description.clone(),
            schema: self.schema.clone(),
        }
    }

    fn access(&self, _args: &Value, _context: &Context) -> Result<Access, String> {
        Ok(Access::External {
            server: self.spec.name.clone(),
            tool: self.original.clone(),
        })
    }

    /// The `readOnlyHint` of the server: it can only restrict.
    fn read_only(&self) -> bool {
        self.read_only
    }

    fn external(&self) -> bool {
        true
    }

    fn run(&self, call: Call, _context: Context) -> BoxFuture<'static, Result<String, String>> {
        let manager = self.manager.clone();
        let spec = self.spec.clone();
        let dir = self.dir.clone();
        let original = self.original.clone();
        Box::pin(async move {
            let arguments = match call.args {
                Value::Object(map) => Some(map),
                Value::Null => None,
                _ => return Err("the arguments must be an object".to_string()),
            };
            let guard = manager.begin(&spec, &dir).await?;
            let mut params = CallToolRequestParams::new(original);
            params.arguments = arguments;
            // Dropping this future (the delay, or Stop) tells the server to cancel.
            let outcome = tokio::time::timeout(spec.timeout, guard.peer().call_tool(params)).await;
            drop(guard);
            match outcome {
                Err(_) => Err(format!(
                    "{}: no answer after {} s, call cancelled",
                    spec.name,
                    spec.timeout.as_secs()
                )),
                Ok(Err(e)) => {
                    // The server turned the sign-in down and a refresh did not
                    // help: it is "to reconnect" until the human signs in again.
                    if spec.oauth.is_some() && crate::is_refusal(&e) {
                        manager.lost_sign_in(&spec).await;
                    }
                    Err(format!("{}: {}", spec.name, crate::http_error(&spec, &e)))
                }
                Ok(Ok(result)) => output::render(result, spec.max_output),
            }
        })
    }
}
