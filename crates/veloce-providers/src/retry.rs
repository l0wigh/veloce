//! Retries and rate limiting. A request is only replayed as long as no
//! response has started to arrive: never any duplicated text.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use reqwest::{RequestBuilder, Response, StatusCode};
use tokio::time::Instant;

use crate::{ProviderError, check_status};

const ATTEMPTS: u32 = 4;
const MAX_WAIT: Duration = Duration::from_secs(60);

/// Next free slot, shared by all the bots of a same provider.
static SLOTS: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);

async fn throttle(url: &str, per_minute: u32) {
    let step = Duration::from_secs(60) / per_minute.max(1);
    let slot = {
        let mut slots = SLOTS.lock().unwrap();
        let now = Instant::now();
        let slot = slots.get(url).copied().unwrap_or(now).max(now);
        slots.insert(url.to_owned(), slot + step);
        slot
    };
    tokio::time::sleep_until(slot).await;
}

fn transient(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429 | 500 | 502 | 503 | 504 | 529)
}

/// Sends the request; retries after 1, 2 then 4 s, or the received `retry-after`.
pub(crate) async fn send(
    request: RequestBuilder,
    url: &str,
    per_minute: Option<u32>,
) -> Result<Response, ProviderError> {
    let mut wait = Duration::from_secs(1);
    for attempt in 1.. {
        if let Some(limit) = per_minute {
            throttle(url, limit).await;
        }
        // A non-replayable body does not happen with our JSON requests.
        let Some(copy) = request.try_clone() else {
            break;
        };
        let last = attempt == ATTEMPTS;
        match copy.send().await {
            Ok(response) if transient(response.status()) && !last => {
                let asked = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse().ok())
                    .map(Duration::from_secs);
                tokio::time::sleep(asked.unwrap_or(wait).min(MAX_WAIT)).await;
            }
            Ok(response) => return check_status(response).await,
            Err(e) if e.is_connect() && !last => tokio::time::sleep(wait).await,
            Err(e) => return Err(e.into()),
        }
        wait *= 2;
    }
    check_status(request.send().await?).await
}
