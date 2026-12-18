//! `show_image`: a bot shows an image of its folder to the human, in the thread.
//! The model only gets a line of text back, never the image.

use std::fs::File;
use std::io::Read;

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use veloce_policy::{Access, resolve};
use veloce_proto::ToolDef;
use veloce_tools::{Call, Context, Tool};

use crate::attachments::{Attachments, UploadError, clean_name};

pub(crate) const SHOW_IMAGE: &str = "show_image";

/// Largest image shown, in bytes.
pub const MAX_IMAGE: u64 = 10 * 1024 * 1024;
/// Starts the result. Read by the model.
const SHOWN: &str = "Shown to the user: ";

pub(crate) struct ShowImage {
    pub attachments: Attachments,
}

impl Tool for ShowImage {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: SHOW_IMAGE.into(),
            description: "Show an image of the project (PNG, JPEG, GIF or WebP, 10 MB at most) \
                          to the user, in the conversation. You do not get to see it."
                .into(),
            schema: json!({"type": "object", "properties": {
                "path": {"type": "string"},
                "caption": {"type": "string", "description": "short text under the image"},
            }, "required": ["path"]}),
        }
    }

    /// The very check of `read`: same resolution (links included), and the
    /// agent judges it under the rules of `read`.
    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        let path = args["path"]
            .as_str()
            .ok_or("argument `path` (string) required")?;
        Ok(Access::Read(resolve(&context.workspace, path)?))
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        let attachments = self.attachments.clone();
        async move {
            let raw = call.args["path"].as_str().unwrap_or_default();
            let path = resolve(&context.workspace, raw)?;
            tokio::task::spawn_blocking(move || show(&attachments, &path))
                .await
                .map_err(|e| e.to_string())?
        }
        .boxed()
    }
}

/// Copies the image into the cache of the attachments.
pub(crate) fn show(attachments: &Attachments, path: &std::path::Path) -> Result<String, String> {
    let shown = path.display();
    let mut file = File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let meta = file.metadata().map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown}: not a file"));
    }
    if meta.len() > MAX_IMAGE {
        return Err(format!("{shown}: too large (10 MB at most)"));
    }
    let mut head = [0; 12];
    let n = file.read(&mut head).map_err(|e| format!("{shown}: {e}"))?;
    if !attachments_is_image(&head[..n]) {
        return Err(format!(
            "{shown}: not an image that can be shown (PNG, JPEG, GIF or WebP, by content; no SVG)"
        ));
    }
    let mut file = File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let mut upload = attachments.upload(MAX_IMAGE).map_err(|e| e.to_string())?;
    let mut buffer = [0; 16 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => upload.write(&buffer[..n]).map_err(|e| match e {
                UploadError::TooLarge => format!("{shown}: too large (10 MB at most)"),
                e => e.to_string(),
            })?,
            Err(e) => return Err(format!("{shown}: {e}")),
        }
    }
    let name = clean_name(&path.file_name().unwrap_or_default().to_string_lossy());
    let stored = upload.finish(&name).map_err(|e| e.to_string())?;
    // Between the two reads the file may have changed.
    if !stored.media_type.starts_with("image/") {
        return Err(format!("{shown}: not an image that can be shown"));
    }
    Ok(format!("{SHOWN}{} (image {})", stored.name, stored.id))
}

fn attachments_is_image(head: &[u8]) -> bool {
    crate::attachments::is_image(head)
}
