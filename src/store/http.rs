// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared policy for the catalog and resumable transfers.

use anyhow::{Context, Result, ensure};
use reqwest::{Client, NoProxy, Proxy, Response, redirect};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn setting(name: &str) -> Option<String> {
    [name.to_lowercase(), name.to_uppercase()]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.trim().is_empty())
}

fn client() -> Result<Client> {
    let mut builder = Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .referer(false)
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else if attempt.url().scheme() != "https"
                && attempt.previous().iter().any(|u| u.scheme() == "https")
            {
                attempt.error("insecure download redirect")
            } else {
                attempt.follow()
            }
        }));
    let bypass = setting("no_proxy").and_then(|list| NoProxy::from_string(&list));
    for name in ["http_proxy", "https_proxy", "all_proxy"] {
        let Some(address) = setting(name) else {
            continue;
        };
        let proxy = match name {
            "http_proxy" => Proxy::http(&address),
            "https_proxy" => Proxy::https(&address),
            _ => Proxy::all(&address),
        }
        .map_err(|_| anyhow::anyhow!("invalid {name} configuration"))?;
        builder = builder.proxy(proxy.no_proxy(bypass.clone()));
    }
    builder
        .build()
        .context("initialize HTTP client with system CA certificates")
}

/// Keep blocking store callers off the UI thread, but allow cancellation during
/// DNS lookup, connection, redirects and stalled reads, even before the first byte.
pub(super) fn run<T>(cancel: &AtomicBool, future: impl Future<Output = Result<T>>) -> Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let mut future = std::pin::pin!(future);
        loop {
            ensure!(!cancel.load(Ordering::Acquire), "download cancelled");
            if let Ok(result) = tokio::time::timeout(Duration::from_millis(50), &mut future).await {
                ensure!(!cancel.load(Ordering::Acquire), "download cancelled");
                return result;
            }
        }
    });
    runtime.shutdown_background();
    result
}

pub(super) async fn get(url: &str, offset: u64) -> Result<Response> {
    let mut request = client()?.get(url).header("Accept-Encoding", "identity");
    if offset > 0 {
        request = request.header("Range", format!("bytes={offset}-"));
    }
    let response = request.send().await.map_err(|e| {
        // Signed redirect query strings and proxy credentials must stay out of diagnostics.
        let reason = if e.is_timeout() {
            "network timeout"
        } else if e.is_redirect() {
            "download redirect rejected"
        } else if e.is_connect() {
            "connection failed, check proxy and system CA certificates"
        } else {
            "network request failed"
        };
        log::warn!("HTTP request failed: {reason} offset={offset}");
        anyhow::anyhow!("{reason}")
    })?;
    log::info!(
        "HTTP response status={} offset={offset}",
        response.status().as_u16()
    );
    Ok(response)
}
