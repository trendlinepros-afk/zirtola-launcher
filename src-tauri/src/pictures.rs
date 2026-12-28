//! A game's picture for the library, when the launcher has no art of its own for it: fetched without the player's login,
//! only from the website this launcher talks to, never through a redirect, and never more than `MAX_BYTES`.

use base64::Engine;
use futures::StreamExt;
use std::time::Duration;

/// (the website takes covers up to 8 MB)
const MAX_BYTES: usize = 8 * 1024 * 1024;
const LIMIT: Duration = Duration::from_secs(30);

/// The picture as a data: URL (the page itself may not fetch anything).
pub async fn fetch(api_base: &str, picture: &str) -> Result<String, String> {
    let url = on_our_site(api_base, picture).ok_or("the picture isn't on the website")?;
    let http = reqwest::Client::builder()
        .user_agent(zirtola_core::api::USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(LIMIT)
        .build()
        .map_err(|e| e.to_string())?;
    let resp = http.get(url).send().await.map_err(|e| e.to_string())?;
    if resp.status() != reqwest::StatusCode::OK {
        return Err(format!("HTTP {}", resp.status()));
    }
    let too_big = || format!("larger than {MAX_BYTES} bytes");
    if resp.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    let mut body = resp.bytes_stream();
    while let Some(part) = body.next().await {
        let part = part.map_err(|e| e.to_string())?;
        if bytes.len() + part.len() > MAX_BYTES {
            return Err(too_big());
        }
        bytes.extend_from_slice(&part);
    }
    let mime = kind(&bytes).ok_or("not a PNG, JPEG or WebP picture")?;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)))
}

/// Same scheme, host and port as the website's API, and no login in the address.
fn on_our_site(api_base: &str, picture: &str) -> Option<url::Url> {
    let base = url::Url::parse(api_base).ok()?;
    let url = url::Url::parse(picture).ok()?;
    let ours = matches!(url.scheme(), "https" | "http") && url.origin() == base.origin();
    (ours && url.username().is_empty() && url.password().is_none()).then_some(url)
}

/// By its first bytes, not by what the server calls it.
fn kind(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if b.len() > 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const API: &str = "https://www.example.test/api/launcher";

    #[test]
    fn only_the_websites_own_address() {
        assert!(on_our_site(API, "https://www.example.test/media/games/a.png").is_some());
        for bad in [
            "https://example.test/a.png",
            "https://www.example.test.other.test/a.png",
            concat!("https://www.example.test", "@", "other.test/a.png"),
            concat!("https://user:pw", "@", "www.example.test/a.png"),
            "http://www.example.test/a.png",
            "https://www.example.test:8443/a.png",
            "file:///C:/a.png",
            "data:image/png;base64,AA",
            "/media/a.png",
            "",
        ] {
            assert!(on_our_site(API, bad).is_none(), "{bad}");
        }
    }

    /// Serves one answer; gives the address and what was asked.
    async fn serve(head: &str, body: Vec<u8>) -> (String, tokio::task::JoinHandle<String>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let head = format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n");
        let asked = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).await.unwrap();
            let _ = s.write_all(head.as_bytes()).await;
            let _ = s.write_all(&body).await;
            let _ = s.shutdown().await;
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        (base, asked)
    }

    async fn get(head: &str, body: Vec<u8>) -> Result<String, String> {
        let (base, _asked) = serve(head, body).await;
        fetch(&format!("{base}/api/launcher"), &format!("{base}/media/a.png")).await
    }

    fn png(len: usize) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        b.resize(len, 0);
        b
    }

    #[tokio::test]
    async fn a_picture_comes_back_as_data_without_a_login_sent() {
        let (base, asked) = serve("200 OK\r\nContent-Type: text/plain", png(20)).await;
        let got = fetch(&format!("{base}/api/launcher"), &format!("{base}/media/a.png")).await.unwrap();
        assert!(got.starts_with("data:image/png;base64,iVBORw0KGgo"), "{got}");
        assert!(!asked.await.unwrap().contains("authorization"));
    }

    #[tokio::test]
    async fn too_large_redirected_missing_or_no_picture_is_refused() {
        // (with the size announced, and without)
        let announced = format!("200 OK\r\nContent-Length: {}", MAX_BYTES + 1);
        assert!(get(&announced, png(20)).await.unwrap_err().contains("larger"));
        assert!(get("200 OK", png(MAX_BYTES + 1)).await.unwrap_err().contains("larger"));
        assert!(get("302 Found\r\nLocation: https://other.test/a.png", vec![]).await.unwrap_err().contains("302"));
        assert!(get("404 Not Found", png(20)).await.unwrap_err().contains("404"));
        assert!(get("200 OK", b"<svg onload='x'/>".to_vec()).await.unwrap_err().contains("not a PNG"));
    }
}
