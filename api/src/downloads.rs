use futures_util::{StreamExt, future, stream::FuturesUnordered};
use std::time::Duration;

/// Race gzip sources using a small sample. Callers still verify the complete archive.
pub(crate) async fn fastest_gzip(client: &reqwest::Client, urls: &[String]) -> Option<usize> {
    if urls.len() == 1 {
        return Some(0);
    }
    const SAMPLE: usize = 128 * 1024;
    let probes: FuturesUnordered<_> = urls
        .iter()
        .enumerate()
        .map(|(i, url)| async move {
            let mut response = client
                .get(url)
                .header("Range", format!("bytes=0-{}", SAMPLE - 1))
                .header("Accept-Encoding", "identity")
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            let mut count = 0;
            while let Some(bytes) = response.chunk().await.ok()? {
                if count < 2
                    && bytes
                        .iter()
                        .zip(&[0x1f, 0x8b][count..])
                        .any(|(a, b)| a != b)
                {
                    return None;
                }
                count += bytes.len();
                if count >= SAMPLE {
                    return Some(i);
                }
            }
            None
        })
        .collect();
    probes.filter_map(future::ready).next().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fastest_gzip_requires_a_full_gzip_sample() {
        use axum::{Router, extract::Path, http::HeaderMap, routing::get};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let app = Router::new().route(
            "/{name}",
            get(|Path(name): Path<String>, headers: HeaderMap| async move {
                assert_eq!(headers["range"], "bytes=0-131071");
                let mut data = vec![0; 128 * 1024];
                if name != "html" {
                    data[..2].copy_from_slice(&[0x1f, 0x8b]);
                }
                if name == "short" {
                    data.pop();
                }
                if name == "slow" {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                data
            }),
        );
        let task = tokio::spawn(async move { axum::serve(server, app).await.unwrap() });
        let urls = ["slow", "short", "html", "fast"].map(|name| format!("{base}/{name}"));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let winner = tokio::time::timeout(Duration::from_secs(2), fastest_gzip(&client, &urls))
            .await
            .unwrap();
        assert_eq!(winner, Some(3));
        assert_eq!(fastest_gzip(&client, &urls[1..3]).await, None);
        assert_eq!(fastest_gzip(&client, &urls[1..2]).await, Some(0));
        assert_eq!(fastest_gzip(&client, &[]).await, None);
        task.abort();
    }
}
