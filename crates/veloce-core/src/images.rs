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
                          to the user, in the conversation, without its metadata (Exif, \
                          text). You do not get to see it."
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
    let mut raw = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_IMAGE + 1).read_to_end(&mut raw))
        .map_err(|e| format!("{shown}: {e}"))?;
    if raw.len() as u64 > MAX_IMAGE {
        return Err(format!("{shown}: too large (10 MB at most)"));
    }
    // The copy shown carries no metadata (places, dates, devices).
    let clean = crate::strip::strip(&raw).map_err(|e| format!("{shown}: {e}"))?;
    let mut upload = attachments.upload(MAX_IMAGE).map_err(|e| e.to_string())?;
    upload.write(&clean).map_err(|e| match e {
        UploadError::TooLarge => format!("{shown}: too large (10 MB at most)"),
        e => e.to_string(),
    })?;
    let name = clean_name(&path.file_name().unwrap_or_default().to_string_lossy());
    let stored = upload.finish(&name).map_err(|e| e.to_string())?;
    // Between the two reads the file may have changed.
    if !stored.media_type.starts_with("image/") {
        return Err(format!("{shown}: not an image that can be shown"));
    }
    Ok(format!("{SHOWN}{} (image {})", stored.name, stored.id))
}

/// The id of the file that a result of `show_image` or `show_html` cites.
pub(crate) fn cited(result: &str) -> Option<&str> {
    let rest = result.strip_prefix(SHOWN)?.trim_end().strip_suffix(')')?;
    let (_, id) = rest
        .rsplit_once(" (image ")
        .or_else(|| rest.rsplit_once(" (artifact "))?;
    crate::attachments::is_id(id).then_some(id)
}

/// `show_html`: a bot shows a page, as one self-contained HTML file, in the thread.
pub(crate) const SHOW_HTML: &str = "show_html";

/// Largest artifact, in bytes.
pub const MAX_ARTIFACT: usize = 2 * 1024 * 1024;
/// Longest name of an artifact, in characters.
const MAX_ARTIFACT_NAME: usize = 80;

pub(crate) struct ShowHtml {
    pub attachments: Attachments,
}

impl Tool for ShowHtml {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: SHOW_HTML.into(),
            description: "Show an HTML page to the user, in the conversation, in a sandbox. \
                          One self-contained file (UTF-8, 2 MB at most): CSS and JavaScript \
                          inline, no network, no external file. Give either `path` (a file of \
                          the project) or `content`. Use the same `name` again for a new \
                          version. You do not get to see it."
                .into(),
            schema: json!({"type": "object", "properties": {
                "name": {"type": "string", "description": "short title, also the file name"},
                "path": {"type": "string", "description": "a file of the project"},
                "content": {"type": "string", "description": "the HTML itself"},
            }, "required": ["name"]}),
        }
    }

    /// With `path`, the very check of `read`. With `content`, nothing is read:
    /// the folder stands for it, which `read` always allows.
    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        let (_, path) = source(args)?;
        match path {
            Some(path) => Ok(Access::Read(resolve(&context.workspace, path)?)),
            None => Ok(Access::Read(context.workspace.clone())),
        }
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        let attachments = self.attachments.clone();
        async move {
            let (name, path) = source(&call.args)?;
            let name = name.to_owned();
            let content = call.args["content"].as_str().map(str::to_owned);
            let path = match path {
                Some(raw) => Some(resolve(&context.workspace, raw)?),
                None => None,
            };
            tokio::task::spawn_blocking(move || {
                let html = match (path, content) {
                    (Some(path), _) => read_html(&path)?,
                    (None, content) => content.unwrap_or_default().into_bytes(),
                };
                keep_html(&attachments, &name, &html)
            })
            .await
            .map_err(|e| e.to_string())?
        }
        .boxed()
    }
}

/// The name, and the path if there is one: exactly one of `path` and `content`.
fn source(args: &Value) -> Result<(&str, Option<&str>), String> {
    let name = args["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or("argument `name` (string) required")?;
    match (args["path"].as_str(), args["content"].as_str()) {
        (Some(_), Some(_)) => Err("give `path` or `content`, not both".into()),
        (None, None) => Err("argument `path` or `content` (string) required".into()),
        (path, _) => Ok((name, path)),
    }
}

fn read_html(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let shown = path.display();
    let file = File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let meta = file.metadata().map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown}: not a file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_ARTIFACT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{shown}: {e}"))?;
    Ok(bytes)
}

/// Stores the page in the cache, marked as an artifact.
pub fn keep_html(attachments: &Attachments, name: &str, html: &[u8]) -> Result<String, String> {
    if html.len() > MAX_ARTIFACT {
        return Err("too large (2 MB at most)".into());
    }
    if std::str::from_utf8(html).is_err() {
        return Err("not UTF-8 text".into());
    }
    let name: String = clean_name(name).chars().take(MAX_ARTIFACT_NAME).collect();
    let mut upload = attachments
        .upload(MAX_ARTIFACT as u64)
        .map_err(|e| e.to_string())?;
    upload.write(html).map_err(|e| e.to_string())?;
    let stored = upload
        .finish_as(&name, crate::attachments::ARTIFACT.to_owned())
        .map_err(|e| e.to_string())?;
    Ok(format!("{SHOWN}{} (artifact {})", stored.name, stored.id))
}

fn attachments_is_image(head: &[u8]) -> bool {
    crate::attachments::is_image(head)
}
