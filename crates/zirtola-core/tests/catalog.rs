//! The library's catalogue: the public list, plus the account's own games when
//! the public one lacks something it owns. Against a small local HTTP server.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zirtola_core::api::{ApiClient, Catalog};

/// How the server treats a catalogue request that carries a login.
#[derive(Clone, Copy, PartialEq)]
enum Site {
    /// Adds the account's own game.
    New,
    /// Ignores the login (the website before this).
    Old,
    Unauthorized,
    Broken,
    /// Never answers.
    Hangs,
}

fn game(id: &str) -> String {
    format!(r##"{{"id":"{id}","title":"{id}","tagline":"","description":"","status":"in_development","store_url":"https://example.test/","platforms":["win64"],"price":null,"checkout_url":null,"bug_report_url":null,"art":{{"accent":"#fff","cover_url":null}}}}"##)
}

/// Returns the client and the list of requests seen (true: with a login).
async fn serve(site: Site) -> (ApiClient, Arc<Mutex<Vec<bool>>>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let log = log.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = s.read(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                let login = String::from_utf8_lossy(&req).to_lowercase().contains("authorization: bearer tok");
                log.lock().unwrap().push(login);
                let public = format!(r#"{{"games":[{}]}}"#, game("public-sample"));
                let (code, body) = match (login, site) {
                    (false, _) | (true, Site::Old) => ("200 OK", public),
                    (true, Site::New) => ("200 OK", format!(r#"{{"games":[{},{},{}]}}"#, game("public-sample"), game("own-sample"), game("other-sample"))),
                    (true, Site::Unauthorized) => ("401 Unauthorized", r#"{"error":"unauthorized"}"#.into()),
                    (true, Site::Broken) => ("500 Oops", "oops".into()),
                    (true, Site::Hangs) => {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        return;
                    }
                };
                let _ = s.write_all(format!("HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            });
        }
    });
    (ApiClient::new(&base).unwrap(), seen)
}

async fn library(api: &ApiClient, owned: &[&str]) -> Vec<String> {
    let owned: Vec<String> = owned.iter().map(|s| s.to_string()).collect();
    let public: Catalog = api.catalog(None).await.unwrap();
    let all = public.with_owned(&owned, api.catalog(Some("tok")), Duration::from_millis(400)).await;
    all.games.into_iter().map(|g| g.id).collect()
}

#[tokio::test]
async fn nothing_missing_asks_once_and_without_the_login() {
    for owned in [&[][..], &["public-sample"][..]] {
        let (api, seen) = serve(Site::Hangs).await;
        assert_eq!(library(&api, owned).await, ["public-sample"]);
        assert_eq!(*seen.lock().unwrap(), [false], "one public request, as before");
    }
}

#[tokio::test]
async fn a_missing_owned_game_is_added_and_nothing_else() {
    let (api, seen) = serve(Site::New).await;
    assert_eq!(library(&api, &["public-sample", "own-sample"]).await, ["public-sample", "own-sample"]);
    assert_eq!(*seen.lock().unwrap(), [false, true]);
}

#[tokio::test]
async fn an_old_failing_or_silent_website_still_gives_the_public_list() {
    for site in [Site::Old, Site::Unauthorized, Site::Broken, Site::Hangs] {
        let (api, _) = serve(site).await;
        let t = Instant::now();
        assert_eq!(library(&api, &["public-sample", "own-sample"]).await, ["public-sample"]);
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }
}
