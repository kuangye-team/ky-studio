use crate::{
    AppState,
    error::{Error, Result},
};
use axum::{Json, extract::State};
use futures_util::{StreamExt, stream::FuturesUnordered};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use url::Url;

const MAX_BYTES: usize = 256 * 1024;
const HEAD_START: Duration = Duration::from_millis(250);
pub(crate) type Cache = Mutex<Option<Cached>>;

pub(crate) struct Cached {
    expires: Instant,
    manifest: Option<(usize, Value)>,
}

fn allowed(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

pub(crate) fn sources(value: &str) -> Result<Vec<Url>> {
    let value = match value.trim() {
        "" => env!("LATEST_JSON_URLS"),
        urls => urls,
    };
    let mut urls = Vec::new();
    for item in value.split(',') {
        let url = Url::parse(item.trim())
            .ok()
            .filter(allowed)
            .ok_or_else(|| Error::invalid("Check the update addresses."))?;
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    Ok(urls)
}

pub(crate) async fn latest(State(state): State<AppState>) -> Result<Json<Value>> {
    state.latest_release(Some).await.map(Json)
}

impl AppState {
    /// Select the first usable manifest. A desktop client can reject a release
    /// missing its platform, or accept it with no update when already current.
    pub async fn latest_release<T>(&self, select: impl Fn(Value) -> Option<T>) -> Result<T> {
        let unavailable =
            || Error::upstream("Could not check for updates. Please try again later.");
        // Concurrent checks share one lookup, including the fallback requests.
        let mut cache = self.latest.lock().await;
        let mut skip = None;
        if let Some(cached) = cache.as_ref().filter(|item| item.expires > Instant::now()) {
            let (index, manifest) = cached.manifest.as_ref().ok_or_else(unavailable)?;
            if let Some(result) = select(manifest.clone()) {
                return Ok(result);
            }
            // Earlier sources may have still been in flight when this one won.
            skip = Some(*index);
        }

        let client = client().map_err(|_| unavailable())?;
        let mut pending = FuturesUnordered::new();
        let urls = &self.config.latest_json_urls;
        let mut sources = (0..urls.len())
            .filter(|&index| Some(index) != skip)
            .peekable();
        // Give the preferred source a head start. Fall back immediately on
        // failure, or race the next source if the current request is slow.
        loop {
            if let Some(index) = sources.next() {
                let request = fetch(&client, &urls[index]);
                pending.push(async move { (index, request.await) });
            }
            let response = tokio::select! {
                response = pending.next() => response,
                _ = tokio::time::sleep(HEAD_START), if sources.peek().is_some() => continue,
            };
            let Some((index, response)) = response else {
                break;
            };
            let Some(manifest) = response else { continue };
            let Some(result) = select(manifest.clone()) else {
                continue;
            };
            *cache = Some(Cached {
                expires: Instant::now() + Duration::from_secs(300),
                manifest: Some((index, manifest)),
            });
            return Ok(result);
        }
        *cache = Some(Cached {
            expires: Instant::now() + Duration::from_secs(10),
            manifest: None,
        });
        Err(unavailable())
    }
}

fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .user_agent("Ky-Studio")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let target = attempt.url();
            let downgrade = attempt
                .previous()
                .last()
                .is_some_and(|url| url.scheme() == "https" && target.scheme() != "https");
            if attempt.previous().len() > 4 || !allowed(target) || downgrade {
                attempt.error("Invalid release redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()
}

async fn fetch(client: &reqwest::Client, source: &Url) -> Option<Value> {
    let mut response = client.get(source.clone()).send().await.ok()?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|n| n > MAX_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let manifest: Value = serde_json::from_slice(&bytes).ok()?;
    let version = manifest["version"].as_str()?;
    let version = semver::Version::parse(version.strip_prefix('v').unwrap_or(version)).ok()?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return None;
    }
    let platforms = manifest["platforms"].as_object()?;
    if platforms.is_empty() {
        return None;
    }
    for package in platforms.values() {
        let url = Url::parse(package["url"].as_str()?).ok()?;
        if !allowed(&url)
            || url.scheme() != "https"
            || package["signature"].as_str()?.trim().is_empty()
        {
            return None;
        }
    }
    Some(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_configured_sources() {
        assert_eq!(
            sources(" ").unwrap(),
            sources(env!("LATEST_JSON_URLS")).unwrap()
        );
        let urls =
            sources(" https://first.test ,http://localhost:8081/feed.json,https://first.test/ ")
                .unwrap();
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].as_str(), "https://first.test/");
        assert_eq!(urls[1].as_str(), "http://localhost:8081/feed.json");
        for url in [
            "file:///feed",
            "https://user:pass@example.com",
            "/feed",
            "https://example.com/#get",
            "https://example.com, ",
            "https://example.com,file:///feed",
        ] {
            assert!(sources(url).is_err());
        }
    }
}
