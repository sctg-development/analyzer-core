//! The web server seen from the network, by a client that writes the requests by hand.

#![cfg(feature = "http")]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use analyzer_panel::http::{MAX_REQUESTS, Source, start};
use analyzer_panel::{assets, http};

/// Product with constant answers: only the transport is tested here.
struct Fixed;

impl Source for Fixed {
    // Not a real panel on purpose: the server must not look inside.
    fn panel(&self) -> String {
        "{\"panel\":1}".into()
    }
    // Different from the panel, so that the two addresses cannot be exchanged unnoticed.
    fn history(&self) -> String {
        "{\"history\":1}".into()
    }
}

/// Server on a free port, stopped at the end of the test.
/// Dropping it ends the thread even when a check fails.
struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn new() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        // Port 0: the tests run at the same time, and each one needs its own.
        let (address, thread) = start("127.0.0.1:0", Arc::new(Fixed), stop.clone()).unwrap();
        Self {
            address,
            stop,
            // `Option`, because `join` takes the handle away from a value that is being dropped.
            thread: Some(thread),
        }
    }

    /// The server closes after each answer, which marks its end.
    /// Sends a text and returns everything received until the server closes.
    fn ask(&self, request: &str) -> String {
        let mut stream = TcpStream::connect(self.address).unwrap();
        // The server may refuse and close before it has read everything.
        let _ = stream.write_all(request.as_bytes());
        // An error here is a closed connection, which some tests expect: they compare the text.
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The thread looks at it several times per second.
        self.stop.store(true, Ordering::Relaxed);
        // Also checks that the server really ends.
        self.thread.take().unwrap().join().unwrap();
    }
}

#[test]
fn the_page_and_its_data_are_served() {
    let server = Server::new();
    // The query is ignored: it only serves to avoid a cache.
    for (path, content) in [
        ("/panel.json", "{\"panel\":1}"),
        ("/history.json?x=1", "{\"history\":1}"),
        ("/", assets::find("index.html").unwrap().body),
        ("/page.js", assets::find("page.js").unwrap().body),
    ] {
        // A complete request, as a browser would write it.
        let answer = server.ask(&format!("GET {path} HTTP/1.1\r\nHost: a\r\n\r\n"));
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{path}");
        // The empty line separates the headers from the content.
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        // The policy is what makes the page harmless, so its absence is a failure.
        assert_eq!(body, content, "{path}");
        assert!(head.contains("Content-Security-Policy: default-src 'none'"));
    }
    // Used by the tools that only check that the instrument is alive.
    let head = server.ask("HEAD / HTTP/1.1\r\n\r\n");
    assert!(head.ends_with("\r\n\r\n"), "a HEAD answer has no body");
}

/// Nobody can write, nor read another file than those of the list.
#[test]
fn everything_else_is_refused() {
    let server = Server::new();
    for (request, status) in [
        // Writing, whatever the address.
        ("POST /panel.json", "405"),
        ("DELETE /", "405"),
        // Leaving the folder, in clear then encoded. There is no folder: only a list of names.
        ("GET /../Cargo.toml", "404"),
        ("GET /%2e%2e/etc/passwd", "404"),
        // Requests for a proxy, and incomplete ones.
        ("GET http://other/", "400"),
        ("GET", "400"),
    ] {
        // The shortest valid request: no header is needed to be refused.
        let answer = server.ask(&format!("{request} HTTP/1.1\r\n\r\n"));
        assert!(
            answer.starts_with(&format!("HTTP/1.1 {status} ")),
            "{request}: {answer}"
        );
    }
    // More than the limit, and without the empty line that would end it.
    let endless = format!("GET / HTTP/1.1\r\nX: {}", "a".repeat(20_000));
    assert_eq!(server.ask(&endless), "");
}

/// Silent visitors take all the places for a while, but not for ever.
#[test]
fn silent_connections_do_not_block_the_server() {
    let server = Server::new();
    // Connected, and never saying anything: a scanner, or a cable pulled out.
    let silent: Vec<_> = (0..MAX_REQUESTS)
        .map(|_| TcpStream::connect(server.address).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    // Refused at once instead of waiting: the measurement must not pay for the visitors.
    assert_eq!(server.ask("GET / HTTP/1.1\r\n\r\n"), "");
    // Closed by the visitors here; by the time limit otherwise.
    // Then the places are given back, one by one.
    drop(silent);
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        server
            .ask("GET / HTTP/1.1\r\n\r\n")
            .starts_with("HTTP/1.1 200")
    );
}

#[test]
// The product must be able to say it in its journal, and go on measuring.
fn an_address_already_in_use_is_an_error() {
    let server = Server::new();
    let stop = Arc::new(AtomicBool::new(false));
    // Same address as a running server.
    assert!(http::start(&server.address.to_string(), Arc::new(Fixed), stop).is_err());
}
