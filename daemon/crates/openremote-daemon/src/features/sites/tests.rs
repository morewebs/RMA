use std::time::{Duration, Instant};

use openremote_core::DeviceId;
use serde_json::json;

use super::door::{Door, is_request, page};
use super::{Trouble, Visits, answered};

#[tokio::test]
async fn a_site_gets_its_own_port_when_that_is_free_and_another_when_it_is_not() {
    let theirs = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = theirs.local_addr().unwrap().port();
    let beside = Door::listen(port, None).await.unwrap();
    assert_ne!(beside.at, port);
    assert!(matches!(
        Door::listen(port, Some(port)).await,
        Err(Trouble::Taken(taken)) if taken == port
    ));

    // The probes above connected to the occupied port. Dropping its listener
    // does not guarantee immediate reuse, or that IPv6 is free on it. Pick a
    // fresh dual-stack candidate and allow for losing the bind race.
    for _ in 0..5 {
        let candidate = Door::listen(0, None).await.unwrap();
        let free = candidate.at;
        drop(candidate);
        match Door::listen(free, Some(free)).await {
            Ok(door) => {
                assert_eq!(door.at, free);
                return;
            }
            Err(Trouble::Taken(taken)) if taken == free => continue,
            Err(err) => panic!("could not listen on {free}: {err:?}"),
        }
    }
    panic!("could not reclaim any of five fresh ports");
}

/// A program that listens on every address answers on loopback too.
#[tokio::test]
async fn a_site_never_takes_the_visitors_of_a_program_here() {
    for everywhere in ["0.0.0.0:0", "[::]:0", "[::1]:0"] {
        let Ok(theirs) = tokio::net::TcpListener::bind(everywhere).await else {
            continue;
        };
        let port = theirs.local_addr().unwrap().port();
        let taken = Door::listen(port, Some(port)).await;
        assert!(matches!(taken, Err(Trouble::Taken(_))), "{everywhere}");
    }
}

#[test]
fn what_the_machine_says_decides() {
    assert!(answered(Some(json!({"ok": true})), 3000).is_ok());
    let silent = answered(Some(json!({"code": "silent"})), 3000).unwrap_err();
    assert_eq!(silent.code(), "silent");
    let refused = answered(Some(json!({"code": "refused", "error": "no"})), 3000).unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string()),
        ("refused", "no".into())
    );
    assert_eq!(answered(None, 3000).unwrap_err().code(), "refused");
}

#[test]
fn a_page_says_what_is_wrong_and_asks_again() {
    let page = page("<gpu> & co", &Trouble::Silent(3000));
    assert!(page.contains("Nothing answers on port 3000 on &lt;gpu> &amp; co."));
    assert!(page.contains("http-equiv=\"refresh\""));
    let (head, body) = page.split_once("\r\n\r\n").unwrap();
    assert!(head.contains(&format!("Content-Length: {}", body.len())));
    assert!(is_request(b"GET / HT"));
    assert!(!is_request(b"\x16\x03\x01"));
}

#[test]
fn a_page_of_many_connections_is_one_visit() {
    let (visits, device, now) = (Visits::default(), DeviceId::new(), Instant::now());
    assert!(visits.begins(device, 3000, now));
    assert!(!visits.begins(device, 3000, now + Duration::from_secs(60)));
    assert!(visits.begins(device, 5173, now + Duration::from_secs(60)));
    assert!(visits.begins(device, 3000, now + Duration::from_secs(60 * 60)));
}
