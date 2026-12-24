//! Subscription quotas that veloce reads itself: OpenCode Go and Mistral Vibe.
//! Vibe is the subscription of `mistral-vibe` only (see [`collect_vibe`]), never
//! the `mistral` API.
//!
//! OpenCode Go:
//! The official API and its response are documented at
//! <https://opencode.ai/docs/console/go/#usage>. Only the built-in Go provider
//! is collected, always through the fixed official HTTPS endpoint: a custom
//! base URL never receives the user's key. OpenCode Zen is not a quota source.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use veloce_core::config::{ProviderConfig, ProviderKind, built_in_providers, secret};
use veloce_proto::{Allowance, QuotaProviderKind, QuotaWindow, QuotaWindowKind};

use veloce_providers::QuotaCache;

use crate::providers::Allowances;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The only usage endpoint confirmed by the current official documentation.
const USAGE_URL: &str = "https://opencode.ai/inference/go/v1/usage";

#[derive(Debug, Deserialize)]
struct Answer {
    usage: Meters,
}

#[derive(Debug, Deserialize)]
struct Meters {
    rolling: Option<Meter>,
    weekly: Option<Meter>,
    monthly: Option<Meter>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meter {
    percent: f64,
    resets_at: Option<String>,
    /// Documented as `ok` or `rate-limited`; unknown values are ignored rather
    /// than presented as a healthy window.
    status: Option<String>,
}

/// Whether this declaration is the built-in Go provider, including its current
/// inference URL. The usage reading itself never derives a URL from it: the
/// built-in inference URL is inconsistent with the current official docs and
/// is tracked separately, outside this quotas change.
pub fn eligible(name: &str, provider: &ProviderConfig) -> bool {
    if name != "opencode-go"
        || provider.kind != ProviderKind::OpenAi
        || provider.api_key_env.as_deref() != Some("OPENCODE_API_KEY")
    {
        return false;
    }
    let built_in = built_in_providers();
    let expected = &built_in["opencode-go"];
    provider.base_url.as_deref() == expected.base_url.as_deref()
}

/// Reads the three Go windows. Errors deliberately contain no response body:
/// it may name an account or repeat sensitive information.
async fn read(client: &reqwest::Client, url: &str, key: &str) -> Result<Vec<QuotaWindow>, String> {
    let response = client
        .get(url)
        .bearer_auth(key)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|_| "OpenCode Go usage is unreachable".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "OpenCode Go usage returned HTTP {}",
            response.status()
        ));
    }
    let answer: Answer = response
        .json()
        .await
        .map_err(|_| "OpenCode Go usage returned an invalid response".to_owned())?;
    let meters = [
        (answer.usage.rolling, QuotaWindowKind::FiveHour),
        (answer.usage.weekly, QuotaWindowKind::Weekly),
        (answer.usage.monthly, QuotaWindowKind::Monthly),
    ];
    let windows: Vec<QuotaWindow> = meters
        .into_iter()
        .filter_map(|(meter, kind)| {
            let meter = meter?;
            if !meter.percent.is_finite()
                || !(0.0..=100.0).contains(&meter.percent)
                || !matches!(meter.status.as_deref(), Some("ok" | "rate-limited"))
            {
                return None;
            }
            let resets_at = meter.resets_at.as_deref().and_then(unix_time);
            if meter.resets_at.is_some() && resets_at.is_none() {
                return None;
            }
            Some(QuotaWindow {
                kind,
                used_percent: meter.percent,
                resets_at,
            })
        })
        .collect();
    if windows.is_empty() {
        return Err("OpenCode Go usage returned no window".to_owned());
    }
    Ok(windows)
}

/// Collects the built-in `opencode-go` provider through [`USAGE_URL`]. Any
/// other declaration, including one with a custom base URL, is ignored before
/// its key is read.
pub async fn collect(
    client: &reqwest::Client,
    name: &str,
    provider: &ProviderConfig,
    cache: &QuotaCache,
) -> bool {
    if !eligible(name, provider) {
        return false;
    }
    let Some(key) = provider.api_key_env.as_deref().and_then(secret) else {
        return false;
    };
    match read(client, USAGE_URL, &key).await {
        Ok(windows) => {
            cache.record(name, QuotaProviderKind::OpencodeGo, windows);
            true
        }
        Err(_) => false,
    }
}

/// Records the allowance of a `mistral-vibe` provider as its monthly window,
/// through the one reader of [`Allowances`]. Without a new successful reading,
/// the cache is left as it is.
pub async fn collect_vibe(
    allowances: &Arc<Allowances>,
    name: &str,
    provider: &ProviderConfig,
    global: &Path,
    cache: &QuotaCache,
) -> bool {
    if provider.kind != ProviderKind::MistralVibe {
        return false;
    }
    let Some(allowance) = allowances.take(name, provider, global).await else {
        return false;
    };
    let window = vibe_window(&allowance);
    cache.record(name, QuotaProviderKind::MistralVibe, vec![window]);
    true
}

fn vibe_window(allowance: &Allowance) -> QuotaWindow {
    QuotaWindow {
        kind: QuotaWindowKind::Monthly,
        used_percent: allowance.used_percent.into(),
        resets_at: allowance.resets.as_deref().and_then(midnight_utc),
    }
}

/// `22 Jan 2027`, as Vibe writes it, to the start of that day in Unix seconds.
fn midnight_utc(text: &str) -> Option<i64> {
    let day = chrono::NaiveDate::parse_from_str(text, "%d %b %Y").ok()?;
    Some(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

/// ISO 8601 to Unix seconds, without keeping the provider's text.
fn unix_time(text: &str) -> Option<i64> {
    let date = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    Some(date.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::task::JoinHandle;

    fn built_in() -> ProviderConfig {
        built_in_providers().remove("opencode-go").unwrap()
    }

    #[test]
    fn only_the_exact_built_in_go_declaration_is_eligible() {
        let provider = built_in();
        assert!(eligible("opencode-go", &provider));
        assert!(!eligible("opencode", &provider));
        assert!(!eligible("OpenCode-Go", &provider));

        let mut custom = built_in();
        custom.base_url = Some("https://example.org/v1".into());
        assert!(!eligible("opencode-go", &custom));
        let mut wrong_kind = built_in();
        wrong_kind.kind = ProviderKind::OpencodeZen;
        assert!(!eligible("opencode-go", &wrong_kind));
        let mut wrong_key = built_in();
        wrong_key.api_key_env = Some("ANOTHER_KEY".into());
        assert!(!eligible("opencode-go", &wrong_key));
        let mut no_key = built_in();
        no_key.api_key_env = None;
        assert!(!eligible("opencode-go", &no_key));
    }

    #[test]
    fn iso_reset_times_become_unix_seconds() {
        assert_eq!(unix_time("2026-11-21T15:00:00.000Z"), Some(1_795_273_200));
        assert_eq!(unix_time("not a date"), None);
    }

    #[test]
    fn a_vibe_allowance_is_one_monthly_window() {
        let allowance = |used_percent, resets: Option<&str>| Allowance {
            used_percent,
            resets: resets.map(str::to_owned),
            pay_as_you_go: false,
        };
        let window = vibe_window(&allowance(112, Some("22 Jan 2027")));
        assert_eq!(window.kind, QuotaWindowKind::Monthly);
        assert_eq!(window.used_percent, 112.0);
        assert_eq!(window.resets_at, Some(1_800_576_000));
        assert_eq!(midnight_utc("2 Feb 2027"), Some(1_801_526_400));
        for unreadable in [None, Some("soon"), Some("31 Feb 2027"), Some("22 Jan")] {
            assert_eq!(vibe_window(&allowance(3, unreadable)).resets_at, None);
        }
    }

    fn vibe_provider(command: &Path) -> ProviderConfig {
        let mut provider = built_in_providers().remove("mistral-vibe").unwrap();
        provider.command = Some(command.display().to_string());
        provider
    }

    #[tokio::test]
    async fn vibe_readings_are_shared_and_a_failure_keeps_the_last_one() {
        use crate::providers::tests::{fake_vibe, sign_vibe_in, vibe_runs};

        let dir = std::env::temp_dir().join(format!("veloce-quotas-vibe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let usage = "Vibe plan: 12% used, resets on 22 Jan 2099.";
        let provider = vibe_provider(&fake_vibe(&dir, usage));
        let cache = QuotaCache::default();
        let kind = QuotaProviderKind::MistralVibe;
        // Due again at once: only a reading under way is shared.
        let allowances = Arc::new(Allowances::new(dir.join("vibe-home"), Duration::ZERO));
        let collect = || collect_vibe(&allowances, "v", &provider, &dir, &cache);

        // Not signed in: nothing is started, nothing is invented.
        assert!(!collect().await);
        assert_eq!(vibe_runs(&dir), 0);
        assert_eq!(cache.get("v", kind), None);

        sign_vibe_in(&dir);
        let (a, b) = tokio::join!(collect(), collect());
        assert!(a ^ b, "one reading, recorded once");
        assert_eq!(vibe_runs(&dir), 1);
        let good = cache.get("v", kind).unwrap();
        assert_eq!(good.windows.len(), 1);
        assert_eq!(good.windows[0].used_percent, 12.0);

        // Not a reading, then no program at all: the last good value stays.
        fake_vibe(&dir, "Not a plan.");
        assert!(!collect().await);
        assert_eq!(vibe_runs(&dir), 2);
        std::fs::remove_file(dir.join("vibe-acp")).unwrap();
        assert!(!collect().await);
        assert_eq!(cache.get("v", kind), Some(good));
        assert_eq!(cache.get("other", kind), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One local HTTP response, and the request received for its assertions.
    async fn answer(status: u16, body: &str) -> (String, JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let body = body.to_owned();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let count = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..count]).into_owned();
            let reason = if status == 200 { "OK" } else { "Error" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            request
        });
        (format!("http://{address}/usage"), task)
    }

    #[tokio::test]
    async fn documented_go_meters_are_read_without_leaking_the_key() {
        let body = r#"{"usage":{
            "rolling":{"status":"ok","percent":30,"resetsAt":"2026-11-21T15:00:00.000Z"},
            "weekly":{"status":"rate-limited","percent":100,"resetsAt":"2026-11-23T00:00:00.000Z"},
            "monthly":{"status":"ok","percent":50,"resetsAt":"2026-12-01T00:00:00.000Z"}
        }}"#;
        let (url, task) = answer(200, body).await;
        let windows = read(&reqwest::Client::new(), &url, "test-secret")
            .await
            .unwrap();
        let request = task.await.unwrap();
        assert!(request.starts_with("GET /usage HTTP/1.1\r\n"), "{request}");
        assert!(
            request.contains("authorization: Bearer test-secret\r\n"),
            "{request}"
        );
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[0].kind, QuotaWindowKind::FiveHour);
        assert_eq!(windows[0].used_percent, 30.0);
        assert_eq!(windows[0].resets_at, Some(1_795_273_200));
        assert_eq!(windows[1].kind, QuotaWindowKind::Weekly);
        assert_eq!(windows[1].used_percent, 100.0);
        assert_eq!(windows[2].kind, QuotaWindowKind::Monthly);
        let serialized = serde_json::to_string(&windows).unwrap();
        assert!(!serialized.contains("test-secret"));
    }

    #[tokio::test]
    async fn authentication_and_entitlement_errors_do_not_leak_their_bodies() {
        for status in [401, 403] {
            let private = "private-account@example.org subscription required";
            let (url, task) = answer(status, &format!("{{\"error\":\"{private}\"}}")).await;
            let error = read(&reqwest::Client::new(), &url, "test-secret")
                .await
                .unwrap_err();
            task.await.unwrap();
            assert!(error.contains(&status.to_string()), "{error}");
            assert!(!error.contains(private), "{error}");
            assert!(!error.contains("test-secret"), "{error}");
        }
    }

    #[tokio::test]
    async fn invalid_meters_never_become_zero_or_a_healthy_window() {
        for meter in [
            r#"{"status":"ok","percent":-1}"#,
            r#"{"status":"ok","percent":101}"#,
            r#"{"status":"unknown","percent":20}"#,
            r#"{"status":"ok","percent":20,"resetsAt":"not-a-date"}"#,
            r#"{"status":"ok","percent":"20"}"#,
        ] {
            let body = format!(r#"{{"usage":{{"rolling":{meter}}}}}"#);
            let (url, task) = answer(200, &body).await;
            let result = read(&reqwest::Client::new(), &url, "test-secret").await;
            task.await.unwrap();
            assert!(result.is_err(), "{meter}: {result:?}");
        }

        // One bad meter does not invalidate another genuinely reported one.
        let body = r#"{"usage":{
            "rolling":{"status":"ok","percent":101},
            "weekly":{"status":"ok","percent":0},
            "monthly":null
        }}"#;
        let (url, task) = answer(200, body).await;
        let windows = read(&reqwest::Client::new(), &url, "test-secret")
            .await
            .unwrap();
        task.await.unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].kind, QuotaWindowKind::Weekly);
        assert_eq!(windows[0].used_percent, 0.0);
    }
}
