//! The command line side of the web interface: `veloce open`, `veloce pair`,
//! `veloce web caddy|nginx`, and what `veloce doctor` and `veloce uninstall` need.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use clap::Subcommand;
use qrcode::render::unicode::Dense1x2;
use qrcode::{EcLevel, QrCode};
use toml_edit::{DocumentMut, Item, Table, value};
use veloce_core::{Config, config};
use veloce_i18n::t;
use veloce_proto::Pairing;

use crate::service;

/// Port of `veloce serve`, and of the service.
pub const DEFAULT_PORT: u16 = 7878;

/// A link opened at once by this computer.
const OPEN_TTL: Duration = Duration::from_secs(60);
/// A code to scan or to type on another device.
const PAIR_TTL: Duration = Duration::from_secs(5 * 60);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(3);
const PUBLIC_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a program that opens a browser is given to fail.
const BROWSER_WAIT: Duration = Duration::from_secs(3);

#[derive(Subcommand)]
pub enum Command {
    /// Prints the Caddy setup for a domain name, and records it as the public
    /// address. The simplest: Caddy gets the certificate by itself.
    Caddy {
        /// Domain name that points to this machine, such as `me.duckdns.org`.
        #[arg(long)]
        domain: String,
        /// Port `veloce serve` listens on.
        #[arg(long, default_value_t = DEFAULT_PORT)]
        port: u16,
    },
    /// Prints the nginx setup for a domain name, and records it as the public
    /// address.
    Nginx {
        /// Domain name that points to this machine, such as `me.duckdns.org`.
        #[arg(long)]
        domain: String,
        /// Port `veloce serve` listens on.
        #[arg(long, default_value_t = DEFAULT_PORT)]
        port: u16,
    },
}

pub fn run(command: Command) -> Result<()> {
    match command {
        Command::Caddy { domain, port } => caddy(&domain, port),
        Command::Nginx { domain, port } => nginx(&domain, port),
    }
}

pub fn local_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// The version announced by `GET <base>/health`; else why there is none.
pub async fn health(base: &str) -> Result<String, String> {
    let url = format!("{}/health", base.trim_end_matches('/'));
    let mut client = reqwest::Client::builder().timeout(PUBLIC_TIMEOUT);
    if base.starts_with("http://127.0.0.1:") {
        // A proxy of the environment must not be asked for this machine.
        client = client.no_proxy().timeout(LOCAL_TIMEOUT);
    }
    let response = async { client.build()?.get(&url).send().await }
        .await
        .map_err(|e| chain(&e.without_url()))?;
    let status = response.status();
    if status != reqwest::StatusCode::OK {
        return Err(format!("HTTP {status}"));
    }
    let body = response.bytes().await.map_err(|e| chain(&e))?;
    serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("veloce")?.as_str().map(str::to_owned))
        .ok_or_else(|| t!("web.not_veloce"))
}

/// An error with its causes: reqwest alone only says that a request failed.
pub(crate) fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}

fn answers(base: &str) -> bool {
    crate::block_on(async { Ok(health(base).await.is_ok()) }).unwrap_or(false)
}

/// Whether the service is installed and runs this binary on this directory.
fn own_service() -> bool {
    service::state() != service::State::NotInstalled && service::is_ours().unwrap_or(false)
}

/// Makes sure the local server answers, starting our service if it is stopped.
fn ensure_server(port: u16) -> Result<()> {
    let base = local_url(port);
    if answers(&base) {
        return Ok(());
    }
    // The service always listens on the default port.
    if port == DEFAULT_PORT && own_service() {
        if service::state() == service::State::Stopped {
            println!("{}", t!("web.server.starting"));
            service::start()?;
        }
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(500));
            if answers(&base) {
                return Ok(());
            }
        }
        bail!(t!("web.server.service_silent", address = base));
    }
    if service::state() == service::State::NotInstalled && port == DEFAULT_PORT {
        bail!(t!("web.server.not_installed", address = base));
    }
    bail!(t!("web.server.silent", address = base, port = port))
}

fn pairing(base: &str, ttl: Duration) -> Result<Pairing> {
    let store = crate::team(None)?.open_store()?;
    crate::serve::devices::pairing(&store, base, ttl)
}

/// Whether there is a screen to open a browser on.
fn has_display(env: impl Fn(&str) -> Option<String>) -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| env(name).is_some_and(|v| !v.is_empty()))
}

/// Runs `program url`. False if it could not be started or failed at once; one
/// that is still running is taken to be the browser itself.
fn launch(program: &str, url: &str, wait: Duration) -> bool {
    let mut command = std::process::Command::new(program);
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // The browser must survive a Ctrl-C in this terminal.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < wait => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

/// `veloce open`: always through the local address.
pub fn open(port: u16) -> Result<()> {
    ensure_server(port)?;
    let pairing = pairing(&local_url(port), OPEN_TTL)?;
    let display = has_display(|name| std::env::var(name).ok());
    if display && launch("xdg-open", &pairing.url, BROWSER_WAIT) {
        println!("{}", t!("web.open.opened"));
    } else {
        println!("{}\n\n  {}\n", t!("web.open.visit"), pairing.url);
        println!("{}", t!("web.open.elsewhere"));
    }
    Ok(())
}

/// The recorded public address, without its final `/`.
fn public_url(global: &Path) -> Result<Option<String>> {
    Ok(Config::load(global, None)?
        .web
        .public_url
        .map(|url| url.trim().trim_end_matches('/').to_owned())
        .filter(|url| !url.is_empty()))
}

/// QR code drawn with half blocks. With `color`, black on white whatever the
/// theme; without, for the usual dark background.
fn qr(text: &str, color: bool) -> Result<String> {
    let code = QrCode::with_error_correction_level(text, EcLevel::L)
        .map_err(|e| anyhow!("QR code: {e}"))?;
    let mut render = code.render::<Dense1x2>();
    if !color {
        // Blocks are then the light foreground of the terminal.
        render
            .dark_color(Dense1x2::Light)
            .light_color(Dense1x2::Dark);
    }
    let image = render.build();
    if !color {
        return Ok(image);
    }
    let lines: Vec<String> = image
        .lines()
        .map(|line| format!("\x1b[38;5;16;48;5;231m{line}\x1b[0m"))
        .collect();
    Ok(lines.join("\n"))
}

fn pair_text(pairing: &Pairing, base: &str, color: bool) -> Result<String> {
    Ok(format!(
        "{}\n\n{}\n\n{}\n\n  {}\n\n{}\n\n  {}\n\n{}",
        t!("web.pair.scan"),
        qr(&pairing.url, color)?,
        t!("web.pair.link"),
        pairing.url,
        t!("web.pair.code", address = base),
        pairing.code,
        t!("web.pair.validity")
    ))
}

/// `veloce pair`: for a phone or another computer, through the public address.
pub fn pair(port: u16) -> Result<()> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let Some(base) = public_url(&global)? else {
        bail!(t!("web.pair.no_public_url"));
    };
    ensure_server(port)?;
    if !base.starts_with("https://") {
        eprintln!("{}", t!("web.pair.not_https", address = base));
    }
    let pairing = pairing(&base, PAIR_TTL)?;
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    println!("{}", pair_text(&pairing, &base, color)?);
    Ok(())
}

/// A public domain name, in lowercase. It is written in config files: nothing
/// but letters, digits, `-` and `.` gets through.
fn domain_name(typed: &str) -> Result<String> {
    let name = typed.to_ascii_lowercase();
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    let labels: Vec<&str> = name.split('.').collect();
    // A numeric ending is an IP address, which gets no certificate here.
    let ok = name.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| label(l))
        && labels
            .last()
            .is_some_and(|l| l.bytes().any(|b| b.is_ascii_alphabetic()));
    ensure!(
        ok,
        t!("web.nginx.bad_domain", domain = typed.escape_debug())
    );
    Ok(name)
}

/// The two server blocks. `domain` has passed `domain_name`.
fn server_block(domain: &str, port: u16) -> String {
    format!(
        r#"# veloce: {domain}
# Behind a proxy, veloce sees every visitor as this machine: the limit per
# address is set here, so that a stranger cannot take all its connections.
limit_req_zone $binary_remote_addr zone=veloce:1m rate=10r/s;

server {{
    listen 80;
    listen [::]:80;
    server_name {domain};
    return 301 https://$host$request_uri;
}}

server {{
    listen 443 ssl;
    listen [::]:443 ssl;
    server_name {domain};

    # Created by certbot.
    ssl_certificate     /etc/letsencrypt/live/{domain}/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/{domain}/privkey.pem;

    client_max_body_size 16k;

    location / {{
        limit_req zone=veloce burst=60 nodelay;
        limit_req_status 429;
        proxy_pass http://127.0.0.1:{port};
        proxy_http_version 1.1;
        # WebSocket.
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $http_host;
        proxy_set_header X-Forwarded-Proto $scheme;
        # A conversation left open stays connected.
        proxy_read_timeout 1d;
        proxy_send_timeout 1d;
    }}
}}
"#
    )
}

/// Sets `[web] public_url` in a config file, keeping the rest of it. Returns
/// whether the file changed.
fn set_public_url(path: &Path, url: &str) -> Result<bool> {
    let text = std::fs::read_to_string(path)
        .with_context(|| t!("web.nginx.no_config", path = path.display()))?;
    let invalid = || t!("setup.provider.bad_config", path = path.display());
    let mut document: DocumentMut = text.parse().with_context(invalid)?;
    let web = document
        .entry("web")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .with_context(invalid)?;
    match web.get_mut("public_url") {
        Some(item) if item.as_str() == Some(url) => return Ok(false),
        Some(item) => *item = value(url),
        None => {
            web.insert("public_url", value(url));
        }
    }
    std::fs::write(path, document.to_string())
        .with_context(|| t!("web.nginx.not_written", path = path.display()))?;
    Ok(true)
}

/// Records `https://<domain>` as the public address of this installation.
fn record(domain: &str, port: u16) -> Result<()> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let path = global.join("config.toml");
    let url = format!("https://{domain}");
    if set_public_url(&path, &url)? {
        eprintln!(
            "{}",
            t!("web.nginx.recorded", url = url, path = path.display())
        );
        // A running server read the previous address when it started.
        if own_service() && service::state() == service::State::Running {
            service::restart()?;
            eprintln!("{}", t!("service.restarted"));
        } else if answers(&local_url(port)) {
            eprintln!("{}", t!("web.nginx.restart_serve"));
        }
    }
    Ok(())
}

/// What to do once the reverse proxy answers.
fn finish(step: u8) {
    eprintln!("\n{step}. {}\n", t!("web.nginx.finish"));
    eprintln!("  loginctl enable-linger");
    eprintln!("  veloce doctor");
    eprintln!("  veloce pair");
}

/// Caddy keeps the Host header, carries WebSockets and renews certificates
/// without being told to.
fn caddy_block(domain: &str, port: u16) -> String {
    format!("{domain} {{\n\treverse_proxy 127.0.0.1:{port}\n}}\n")
}

/// `veloce web caddy`. Like `nginx`, nothing in `/etc` is touched: the file
/// may already serve other sites.
fn caddy(typed: &str, port: u16) -> Result<()> {
    let domain = domain_name(typed)?;
    record(&domain, port)?;
    eprintln!("\n{}\n", t!("web.caddy.paste", domain = domain));
    println!("{}", caddy_block(&domain, port));
    eprintln!("{}\n", t!("web.caddy.reload"));
    eprintln!("  sudo systemctl reload caddy");
    finish(3);
    Ok(())
}

/// `veloce web nginx`. The server blocks go to stdout, everything else to
/// stderr, so that the output can be piped into a file. Nothing in `/etc` is
/// touched.
fn nginx(typed: &str, port: u16) -> Result<()> {
    let domain = domain_name(typed)?;
    record(&domain, port)?;
    eprintln!("\n{}\n", t!("web.nginx.certificate", domain = domain));
    eprintln!("  sudo apt install nginx certbot python3-certbot-nginx");
    eprintln!(
        "  sudo certbot certonly --nginx -d {domain} --deploy-hook \"systemctl reload nginx\""
    );
    eprintln!("\n{}\n", t!("web.nginx.paste"));
    println!("{}", server_block(&domain, port));
    eprintln!("{}\n", t!("web.nginx.enable"));
    eprintln!("  sudo ln -s /etc/nginx/sites-available/veloce /etc/nginx/sites-enabled/");
    eprintln!("  sudo nginx -t && sudo systemctl reload nginx");
    finish(4);
    Ok(())
}

/// Launcher that `install.sh` writes for Linux desktops.
fn shortcut() -> Option<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let data = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))?;
    Some(data.join("applications/veloce.desktop"))
}

/// Removes `file` if it is a launcher of this binary.
fn remove_launcher(file: &Path, exe: &Path) {
    let command = format!("Exec=\"{}\" open", exe.display());
    if std::fs::read_to_string(file).is_ok_and(|text| text.lines().any(|line| line == command)) {
        let _ = std::fs::remove_file(file);
    }
}

/// For `veloce uninstall`.
pub fn remove_shortcut(exe: &Path) {
    if let Some(file) = shortcut() {
        remove_launcher(&file, exe);
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("veloce-web-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_a_plain_domain_name_is_accepted() {
        assert_eq!(domain_name("Me.DuckDNS.org").unwrap(), "me.duckdns.org");
        for good in ["a.example", "xn--bcher-kva.example", "a-1.b.co"] {
            assert!(domain_name(good).is_ok(), "{good}");
        }
        let long = format!("{}.org", "a".repeat(64));
        for bad in [
            "",
            "localhost",
            "192.168.1.10",
            "https://me.duckdns.org",
            "me.duckdns.org/",
            "me.duckdns.org:8443",
            "me.duckdns.org.",
            " me.duckdns.org",
            "-a.example",
            "a-.example",
            "a..example",
            "a_b.example",
            "a.org;return",
            "a.org\nserver {",
            "a.org\"",
            "*.duckdns.org",
            "café.example",
            long.as_str(),
        ] {
            assert!(domain_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_server_block_has_what_the_web_interface_needs() {
        let block = server_block("me.duckdns.org", 9000);
        for line in [
            "return 301 https://$host$request_uri;",
            "proxy_pass http://127.0.0.1:9000;",
            "proxy_http_version 1.1;",
            "proxy_set_header Upgrade $http_upgrade;",
            "proxy_set_header Connection \"upgrade\";",
            "proxy_set_header Host $http_host;",
            "proxy_set_header X-Forwarded-Proto $scheme;",
            "proxy_read_timeout 1d;",
            "limit_req_zone $binary_remote_addr zone=veloce:1m rate=10r/s;",
            "limit_req zone=veloce burst=60 nodelay;",
            "/etc/letsencrypt/live/me.duckdns.org/fullchain.pem;",
        ] {
            assert!(block.contains(line), "{line}");
        }
        assert_eq!(block.matches('{').count(), block.matches('}').count());
    }

    #[test]
    fn the_caddy_block_names_the_site_and_the_port() {
        assert_eq!(
            caddy_block("me.duckdns.org", 7878),
            "me.duckdns.org {\n\treverse_proxy 127.0.0.1:7878\n}\n"
        );
    }

    #[test]
    fn the_public_url_is_recorded_without_touching_the_rest() {
        let dir = temp("config");
        let path = dir.join("config.toml");
        let url = "https://me.duckdns.org";
        assert!(set_public_url(&path, url).is_err(), "no config yet");

        let before = "# mine\nlang = \"fr\"\n\n[providers.mock]\nkind = \"mock\" # kept\n";
        std::fs::write(&path, before).unwrap();
        assert!(set_public_url(&path, url).unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(before), "{text}");
        assert!(text.ends_with("[web]\npublic_url = \"https://me.duckdns.org\"\n"));
        assert!(!set_public_url(&path, url).unwrap());
        assert_eq!(public_url(&dir).unwrap().as_deref(), Some(url));

        for before in [
            "[web]\n# old\npublic_url = \"http://a.example\"\n\n[providers.mock]\nkind = \"mock\"\n",
            "web = { public_url = \"http://a.example\" }\n",
            "[web]\n",
        ] {
            std::fs::write(&path, before).unwrap();
            assert!(set_public_url(&path, url).unwrap());
            assert_eq!(public_url(&dir).unwrap().as_deref(), Some(url), "{before}");
        }

        std::fs::write(&path, "web = 3\n").unwrap();
        assert!(set_public_url(&path, url).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "web = 3\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_pairing_shows_the_code_and_a_qr_that_reads_either_way() {
        let pairing = Pairing {
            url: format!("https://me.duckdns.org/pair#c={}", "a".repeat(64)),
            code: "ABCD-EFGH".into(),
            qr_svg: String::new(),
            expires_at: 0,
        };
        let plain = pair_text(&pairing, "https://me.duckdns.org", false).unwrap();
        assert!(plain.contains(&pairing.url) && plain.contains("ABCD-EFGH"));
        assert!(!plain.contains('\x1b'));
        let drawn = qr(&pairing.url, true).unwrap();
        // It fits in a narrow terminal.
        for line in qr(&pairing.url, false).unwrap().lines() {
            assert!(line.chars().count() <= 60, "{line}");
        }
        assert!(
            drawn
                .lines()
                .all(|l| l.starts_with("\x1b[38;5;16;48;5;231m"))
        );
        // The quiet zone is light: blank when black on white, full otherwise.
        assert!(drawn.lines().next().unwrap().contains("m    "));
        assert!(qr(&pairing.url, false).unwrap().starts_with("████"));
    }

    /// Answers one request with `status` and `body`.
    async fn fake(status: &'static str, body: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await;
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
        });
        format!("http://{address}")
    }

    #[test]
    fn only_veloce_passes_the_health_check() {
        crate::block_on(async {
            let good = fake("200 OK", r#"{"veloce":"1.2.3"}"#).await;
            assert_eq!(health(&good).await, Ok("1.2.3".to_owned()));
            let other = fake("200 OK", "<html>welcome to nginx</html>").await;
            assert!(health(&other).await.is_err());
            let refused = fake("403 Forbidden", "").await;
            assert!(health(&refused).await.unwrap_err().contains("403"));
            assert!(health("http://127.0.0.1:1").await.is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_display_is_needed_for_a_browser() {
        assert!(!has_display(|_| None));
        assert!(!has_display(|_| Some(String::new())));
        assert!(has_display(
            |name| (name == "WAYLAND_DISPLAY").then(|| "w".into())
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_browser_that_does_not_start_is_noticed() {
        let wait = Duration::from_millis(500);
        assert!(launch("true", "x", wait));
        assert!(!launch("false", "x", wait));
        assert!(!launch("veloce-no-such-program", "x", wait));
        // Still running: it is the browser.
        assert!(launch("sleep", "2", wait));
    }

    #[test]
    fn only_our_launcher_is_removed() {
        let dir = temp("shortcut");
        let file = dir.join("veloce.desktop");
        std::fs::write(&file, "[Desktop Entry]\nExec=\"/opt/veloce\" open\n").unwrap();
        remove_launcher(&file, Path::new("/usr/bin/veloce"));
        assert!(file.exists());
        remove_launcher(&file, Path::new("/opt/veloce"));
        assert!(!file.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
