use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

#[test]
fn retains_version_notes_for_the_details_panel(){
    let versions=parse(br#"{"schema_version":1,"extensions":{"ares":{"version":"1.0.6","changelog":"Resume downloads."}}}"#).unwrap();
    assert_eq!(versions.notes["ares"],"Resume downloads.");
}

#[test]
fn compares_semantic_versions_without_false_updates() {
    let versions =
        parse(br#"{"schema_version":1,"extensions":{"nereus":{"version":"1.0.10+release"}}}"#)
            .unwrap();
    for (installed, expected) in [
        ("1.0.9", true),
        ("1.0.10+local", false),
        ("1.0.11", false),
        ("invalid", false),
    ] {
        assert_eq!(newer(&versions, "nereus", installed).is_some(), expected);
    }
    assert!(newer(&versions, "unknown", "1.0.0").is_none());
    let pre =
        parse(br#"{"schema_version":1,"extensions":{"nereus":{"version":"2.0.0-beta.2"}}}"#)
            .unwrap();
    assert!(newer(&pre, "nereus", "2.0.0-beta.1").is_some());
    assert!(newer(&pre, "nereus", "2.0.0").is_none());
}

#[test]
fn rejects_bad_feeds_and_keeps_valid_entries() {
    for bytes in [
        b"{}".as_slice(),
        b"<html>error</html>",
        br#"{"schema_version":2,"extensions":{}}"#,
        br#"{"schema_version":1,"extensions":{"nereus":{"version":"bad"}}}"#,
        br#"{"schema_version":1,"extensions":{"../bad":{"version":"1.0.0"}}}"#,
    ] {
        assert!(parse(bytes).is_err());
    }
    assert!(parse(br#"{"schema_version":1,"extensions":{}}"#).unwrap().is_empty());

    let mixed = parse(
        br#"{"schema_version":1,"extensions":{"nereus":{"version":"v1.2.3"},"broken":{"version":"not-semver"}}}"#,
    )
    .unwrap();
    assert_eq!(mixed.get("nereus"), Some(&Version::new(1, 2, 3)));
    assert!(!mixed.contains_key("broken"));
}

#[test]
fn fetch_handles_http_errors_bad_json_and_size_limits() {
    for (status, body, success) in [
        (
            "200 OK",
            r#"{"schema_version":1,"extensions":{"nereus":{"version":"1.0.2"}}}"#.to_owned(),
            true,
        ),
        ("404 Not Found", "{}".into(), false),
        ("429 Too Many Requests", "{}".into(), false),
        ("200 OK", "not JSON".into(), false),
        ("200 OK", " ".repeat(MAX_BYTES as usize + 1), false),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            assert!(line.starts_with("GET /versions "));
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            let _ = write!(
                socket,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        assert_eq!(
            fetch(&client, &format!("http://{address}/versions")).is_ok(),
            success
        );
        server.join().unwrap();
    }
}

#[test]
fn connection_timeout_is_a_failed_check() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(100))
        .build()
        .unwrap();
    assert!(fetch(&client, &format!("http://{address}/versions")).is_err());
}

#[test]
#[ignore = "requires the public Gist; run explicitly when verifying the live feed"]
fn live_gist_uses_the_production_fetcher() {
    let versions = check().expect("live Gist is readable");
    assert!(!versions.is_empty());
    assert!(versions.contains_key("odesli"));
    println!("Live Gist: {} extension versions", versions.len());
}

#[test]
fn migration_fingerprints_find_updates_without_legacy_names_in_the_feed() {
    let fingerprint=crate::extensions::identity_fingerprint("previous-downloader");
    let feed=serde_json::json!({"schema_version":1,"extensions":{"hera":{"version":"1.0.5","legacy_fingerprints":[fingerprint]}}});
    assert!(!feed.to_string().contains("previous-downloader"));
    let versions=parse(feed.to_string().as_bytes()).unwrap();
    assert_eq!(newer(&versions,"previous-downloader","1.0.4"),Some(&Version::new(1,0,5)));
    assert_eq!(newer(&versions,"hera","1.0.4"),Some(&Version::new(1,0,5)));
}
