use std::time::Duration;

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use veloce_policy::Access;
use veloce_proto::ToolDef;

use crate::{Call, Context, Tool, arg, def};

const MAX_BODY: usize = 500_000;

pub struct HttpFetch;

impl Tool for HttpFetch {
    fn def(&self) -> ToolDef {
        def(
            "http_fetch",
            "GET a URL and return the body. Redirects are not followed.",
            json!({"url": {"type": "string"}}),
            &["url"],
        )
    }

    fn access(&self, args: &Value, _: &Context) -> Result<Access, String> {
        let url = arg(args, "url")?;
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err("only http and https URLs".into());
        }
        Ok(Access::Network(url.to_owned()))
    }

    fn run(&self, call: Call, _: Context) -> BoxFuture<'static, Result<String, String>> {
        async move {
            // No redirection: the approved URL is the only one contacted.
            let client = reqwest::Client::builder()
                .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|e| e.to_string())?;
            let mut response = client
                .get(arg(&call.args, "url")?)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let status = response.status();
            if let Some(next) = response.headers().get("location") {
                return Ok(format!("{status}, location: {next:?}"));
            }
            let mut body = Vec::new();
            while body.len() < MAX_BODY {
                match response.chunk().await.map_err(|e| e.to_string())? {
                    Some(chunk) => body.extend_from_slice(&chunk),
                    None => break,
                }
            }
            Ok(format!("{status}\n{}", String::from_utf8_lossy(&body)))
        }
        .boxed()
    }
}
