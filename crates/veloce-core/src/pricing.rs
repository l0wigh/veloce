//! What a model call costs: the price set in the config, else the one the
//! provider publishes, kept on disk so that no turn ever waits for it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use veloce_memory::UsageRow;
use veloce_providers::{ModelApi, Rates, list_priced, rates};

use crate::config::Price;

/// Age from which published prices are asked again, in seconds.
const REFRESH: i64 = 24 * 3600;
/// Age from which they are no longer trusted.
const EXPIRY: i64 = 7 * 24 * 3600;
/// Pause between two attempts that bring nothing.
const RETRY: Duration = Duration::from_secs(3600);

/// The content of `prices/<provider>.json`.
#[derive(Serialize, Deserialize)]
struct Cache {
    /// Another address may mean other prices.
    url: String,
    fetched: i64,
    models: BTreeMap<String, Value>,
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn file(global: &Path, provider: &str) -> PathBuf {
    global.join("prices").join(format!("{provider}.json"))
}

/// Best effort: without the file, costs are only unknown.
fn write(path: &Path, url: &str, models: &BTreeMap<String, Value>) {
    let cache = Cache {
        url: url.to_owned(),
        fetched: now(),
        models: models.clone(),
    };
    let (Some(dir), Ok(text)) = (path.parent(), serde_json::to_string(&cache)) else {
        return;
    };
    // Renamed into place: another process never reads half a file.
    let partial = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&partial, text).is_ok() {
        let _ = std::fs::rename(&partial, path);
    }
}

/// Price files already parsed, with the date and size they had then. Shared by
/// the whole process: a consulted bot is built anew for each request.
type Parsed = BTreeMap<PathBuf, ((SystemTime, u64), Arc<Cache>)>;
static PARSED: LazyLock<Mutex<Parsed>> = LazyLock::new(Mutex::default);

/// Reads a price file again only if it has changed.
fn read(path: &Path) -> Option<Arc<Cache>> {
    let data = std::fs::metadata(path).ok()?;
    let version = (data.modified().ok()?, data.len());
    let mut parsed = PARSED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((seen, cache)) = parsed.get(path)
        && *seen == version
    {
        return Some(cache.clone());
    }
    let text = std::fs::read_to_string(path).ok()?;
    let cache: Arc<Cache> = Arc::new(serde_json::from_str(&text).ok()?);
    parsed.insert(path.to_owned(), (version, cache.clone()));
    Some(cache)
}

/// Last attempt to fetch each price file, by file and address. Shared by the
/// whole process, like `PARSED`.
static TRIED: LazyLock<Mutex<BTreeMap<(PathBuf, String), Instant>>> = LazyLock::new(Mutex::default);

pub(crate) fn save(global: &Path, provider: &str, url: &str, models: &BTreeMap<String, Value>) {
    // The name of a provider is free text: it must stay a file name.
    if !provider.contains(['/', '\\']) {
        write(&file(global, provider), url, models);
    }
}

/// Prices a provider publishes in its model list.
#[derive(Clone)]
pub(crate) struct Published {
    file: PathBuf,
    url: String,
    key_env: Option<String>,
    /// Ask for them in the background when they get old.
    refresh: bool,
}

impl Published {
    pub(crate) fn new(
        global: &Path,
        provider: &str,
        url: String,
        key_env: Option<String>,
        refresh: bool,
    ) -> Self {
        Self {
            file: file(global, provider),
            url,
            key_env,
            refresh: refresh && !provider.contains(['/', '\\']),
        }
    }

    fn cache(&self) -> Option<Arc<Cache>> {
        read(&self.file).filter(|cache| cache.url == self.url)
    }

    /// Notes an attempt, unless one was made too recently.
    fn claim(&self) -> bool {
        let key = (self.file.clone(), self.url.clone());
        let mut tried = TRIED.lock().unwrap_or_else(|e| e.into_inner());
        if tried.get(&key).is_some_and(|t| t.elapsed() < RETRY) {
            return false;
        }
        tried.insert(key, Instant::now());
        true
    }
}

#[derive(Clone)]
pub(crate) struct Pricing {
    /// From the config, by model.
    prices: BTreeMap<String, Price>,
    published: Option<Published>,
}

impl Pricing {
    pub(crate) fn new(prices: BTreeMap<String, Price>, published: Option<Published>) -> Self {
        Self { prices, published }
    }

    /// Starts fetching the published prices if they are old, without waiting.
    /// Must be called from within the async runtime.
    pub(crate) fn refresh(&self) {
        let Some(published) = self.published.as_ref().filter(|p| p.refresh) else {
            return;
        };
        if published
            .cache()
            .is_some_and(|c| now() - c.fetched < REFRESH)
        {
            return;
        }
        if !published.claim() {
            return;
        }
        let key = match &published.key_env {
            Some(var) => match crate::config::secret(var) {
                Some(key) => Some(key),
                None => return,
            },
            None => None,
        };
        let (path, url) = (published.file.clone(), published.url.clone());
        tokio::spawn(async move {
            if let Ok((_, models)) = list_priced(ModelApi::OpenAi, &url, key.as_deref()).await {
                write(&path, &url, &models);
            }
        });
    }

    fn rates(&self, model: &str, at: i64) -> Option<Rates> {
        if let Some(price) = self.prices.get(model) {
            return Some(Rates {
                input: price.input,
                output: price.output,
                cache_read: price.cache_read,
                cache_write: price.cache_write,
            });
        }
        let cache = self.published.as_ref()?.cache()?;
        if at - cache.fetched > EXPIRY {
            return None;
        }
        rates(cache.models.get(model)?, at)
    }

    /// Millionths of a dollar for the call of `row`; None if it cannot be told.
    pub(crate) fn cost(&self, model: &str, row: &UsageRow) -> Option<i64> {
        // Nothing reported is not the same as free.
        if (row.input, row.output, row.cache_read, row.cache_write) == (0, 0, 0, 0) {
            return None;
        }
        let rates = self.rates(model, row.created)?;
        // `input` includes what was read from and written to cache.
        let plain = (row.input - row.cache_read - row.cache_write).max(0);
        let mut total = 0.0;
        for (tokens, price) in [
            (plain, Some(rates.input)),
            (row.output, Some(rates.output)),
            (row.cache_read, rates.cache_read),
            (row.cache_write, rates.cache_write),
        ] {
            if tokens > 0 {
                // Dollars per million tokens are millionths per token.
                total += tokens as f64 * price?;
            }
        }
        Some(total.round() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn row(input: i64, output: i64, cache_read: i64, cache_write: i64) -> UsageRow {
        UsageRow {
            created: now(),
            input,
            output,
            cache_read,
            cache_write,
            ..UsageRow::default()
        }
    }

    /// A global folder with a published price for `m` and `n` on provider `p`.
    fn setup(test: &str, extra: &str) -> (PathBuf, Config) {
        let home = std::env::temp_dir().join(format!("veloce-price-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let provider = "[providers.p]\nkind='openai'\nbase_url='http://x'\n";
        std::fs::write(home.join("config.toml"), format!("{provider}{extra}")).unwrap();
        let cost = serde_json::json!({"text": {
            "input": {"price": 3.0, "cache": {"read": 0.3}},
            "output": {"price": 15.0}
        }});
        let models = [("m".to_owned(), cost.clone()), ("n".to_owned(), cost)].into();
        save(&home, "p", "http://x", &models);
        let config = Config::load(&home, None).unwrap();
        (home, config)
    }

    #[test]
    fn cache_tokens_are_not_billed_twice() {
        let (home, config) = setup("cache", "");
        let pricing = config.pricing("p", &home).unwrap();
        // 600 × 3 + 100 × 15 + 400 × 0.3
        assert_eq!(pricing.cost("m", &row(1000, 100, 400, 0)), Some(3420));
    }

    #[test]
    fn a_rewritten_price_file_is_read_again() {
        let (home, config) = setup("reload", "");
        let pricing = config.pricing("p", &home).unwrap();
        assert_eq!(pricing.cost("m", &row(1000, 0, 0, 0)), Some(3000));
        let cost = serde_json::json!({"text": {
            "input": {"price": 12.5}, "output": {"price": 15.0}
        }});
        save(&home, "p", "http://x", &[("m".to_owned(), cost)].into());
        assert_eq!(pricing.cost("m", &row(1000, 0, 0, 0)), Some(12_500));
    }

    #[test]
    fn a_missing_price_gives_no_cost() {
        let (home, config) = setup("unknown", "");
        let pricing = config.pricing("p", &home).unwrap();
        assert_eq!(pricing.cost("other", &row(10, 1, 0, 0)), None);
        // No published price for writing to cache.
        assert_eq!(pricing.cost("m", &row(10, 1, 0, 5)), None);
        assert_eq!(pricing.cost("m", &row(0, 0, 0, 0)), None);
        let old = UsageRow {
            created: now() + EXPIRY + 60,
            ..row(10, 1, 0, 0)
        };
        assert_eq!(pricing.cost("m", &old), None);
        assert!(config.pricing("claude-code", &home).is_none());
    }

    #[test]
    fn the_config_wins_over_the_published_price() {
        let set = "[prices.\"p/m\"]\ninput=1\noutput=2\ncache_write=4\n";
        let (home, config) = setup("config", set);
        let pricing = config.pricing("p", &home).unwrap();
        // 5 × 1 + 10 × 2 + 5 × 4
        assert_eq!(pricing.cost("m", &row(10, 10, 0, 5)), Some(45));
        // The whole entry is replaced: no price left for cache reads.
        assert_eq!(pricing.cost("m", &row(10, 10, 5, 0)), None);
        assert_eq!(pricing.cost("n", &row(10, 0, 0, 0)), Some(30));
        let negative = "[prices.\"p/m\"]\ninput=-1\noutput=2\n";
        std::fs::write(home.join("config.toml"), negative).unwrap();
        assert!(Config::load(&home, None).is_err());
    }
}
